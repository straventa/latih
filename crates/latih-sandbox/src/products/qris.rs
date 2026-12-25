//! Dynamic QRIS: generate 47, query 51, notify 52, cancel 77, refund 78.

use crate::core::{push_bounded, Core};
use crate::delivery::{Accept, Notice, Sent};
use crate::products::payment::{self, fingerprint, Payment, FAILED, PENDING, SUCCESS};
use crate::products::{status_text, Product};
use crate::snap::{Call, Fail, Route, Success, BAD_FORMAT, MISSING};
use crate::view::{Money, PaymentView};
use crate::{time, CommandError, Fault, Millis, Outcome};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;

const NOTIFY_PATH: &str = "/v1.0/qr/qr-mpm-notify";
/// How long a QR is open when the app gives no `validityPeriod`.
const OPEN_MS: u64 = 15 * 60 * 1000;

/// The notification (52). A fault on a pending payment claims it was paid.
fn notice(payment: &Payment, now: Millis, fault: Option<Fault>) -> Notice {
    let status = match (payment.status(now), fault) {
        (PENDING, Some(_)) => SUCCESS,
        (status, _) => status,
    };
    let mut body = json!({
        "originalReferenceNo": payment.reference_no,
        "originalPartnerReferenceNo": payment.partner_reference_no,
        "latestTransactionStatus": status,
        "transactionStatusDesc": status_text(status),
        "amount": payment.amount.json(),
        "additionalInfo": {},
    });
    if let Some(store) = &payment.store_id {
        body["externalStoreId"] = store.as_str().into();
    }
    Notice {
        product: Product::Qris,
        reference: payment.reference_no.clone(),
        path: NOTIFY_PATH,
        url: None,
        body,
        amount_at: Some("/amount/value"),
        status_at: Some("/latestTransactionStatus"),
        accept: Accept::Codes(vec!["2005200".into()]),
        retry: true,
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct State {
    payments: VecDeque<Payment>,
}

/// Actions on one QR, named by its `referenceNo`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Command {
    Pay {
        reference_no: String,
        #[serde(default)]
        fault: Option<Fault>,
    },
    Fail {
        reference_no: String,
        #[serde(default)]
        fault: Option<Fault>,
    },
    /// Ends the validity period now. No notification is sent.
    Expire { reference_no: String },
    /// `amount` is like `10000.00`; without it, all that is left.
    Refund {
        reference_no: String,
        #[serde(default)]
        amount: Option<String>,
    },
    /// Sends the notification for the current status.
    Notify {
        reference_no: String,
        #[serde(default)]
        fault: Option<Fault>,
    },
}

impl State {
    pub(crate) const ROUTES: &'static [Route<State>] = &[
        Route {
            method: "POST",
            path: "/v1.0/qr/qr-mpm-generate",
            service: "47",
            run: State::generate,
        },
        Route {
            method: "POST",
            path: "/v1.0/qr/qr-mpm-query",
            service: "51",
            run: State::query,
        },
        Route {
            method: "POST",
            path: "/v1.0/qr/qr-mpm-cancel",
            service: "77",
            run: State::cancel,
        },
        Route {
            method: "POST",
            path: "/v1.0/qr/qr-mpm-refund",
            service: "78",
            run: State::refund,
        },
    ];

    fn generate(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let partner = call.required("partnerReferenceNo", 64)?;
        let amount = call.money("amount")?.ok_or(MISSING)?;
        if amount.0 == 0 {
            return Err(BAD_FORMAT);
        }
        call.money("feeAmount")?;
        for (name, max) in [
            ("merchantId", 64),
            ("subMerchantId", 32),
            ("storeId", 64),
            ("terminalId", 16),
        ] {
            call.text(name, max)?;
        }
        let now = core.now();
        let expires_at = match call.time("validityPeriod")? {
            Some(at) if at <= now => return Err(BAD_FORMAT),
            Some(at) => at,
            None => now.saturating_add(OPEN_MS),
        };
        payment::unused(&self.payments, partner, call)?;
        if amount.0 > core.config.limits.max_amount {
            return Err(Fail(403, 2));
        }
        let payment = Payment {
            reference_no: core.reference(),
            partner_reference_no: partner.into(),
            external_id: call.external_id.clone(),
            amount,
            request_hash: fingerprint(call),
            store_id: call.text("storeId", 64)?.map(str::to_string),
            status: PENDING.into(),
            created_at: now,
            expires_at: Some(expires_at),
            paid_at: None,
            refunds: Vec::new(),
        };
        let mut body = json!({
            "referenceNo": payment.reference_no,
            "partnerReferenceNo": partner,
            "qrContent": format!("LATIH-TEST-{}", payment.reference_no),
        });
        for name in ["storeId", "terminalId"] {
            if let Some(value) = call.text(name, 64)? {
                body[name] = value.into();
            }
        }
        let max = core.config.limits.max_payments;
        push_bounded(&mut self.payments, payment, max);
        Ok(Success::ok(body))
    }

    fn query(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        if call.required("serviceCode", 2)? != "47" {
            return Err(BAD_FORMAT);
        }
        let now = core.now();
        let payment = payment::original(&mut self.payments, call)?;
        let status = payment.status(now);
        let mut body = json!({
            "originalReferenceNo": payment.reference_no,
            "originalPartnerReferenceNo": payment.partner_reference_no,
            "originalExternalId": payment.external_id,
            "serviceCode": "47",
            "latestTransactionStatus": status,
            "transactionStatusDesc": status_text(status),
            "amount": payment.amount.json(),
        });
        if let Some(at) = payment.paid_at {
            body["paidTime"] = time::format(at).into();
        }
        Ok(Success::ok(body))
    }

    fn cancel(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        call.required("merchantId", 64)?;
        call.required("reason", 256)?;
        let amount = call.money("amount")?;
        let now = core.now();
        let payment = payment::original(&mut self.payments, call)?;
        payment.cancel(now, amount)?;
        Ok(Success::ok(json!({
            "originalReferenceNo": payment.reference_no,
            "originalPartnerReferenceNo": payment.partner_reference_no,
            "originalExternalId": payment.external_id,
            "cancelTime": time::format(now),
        })))
    }

    fn refund(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let (payment, refund) = payment::refund(&mut self.payments, core, call)?;
        Ok(Success::ok(json!({
            "originalReferenceNo": payment.reference_no,
            "originalPartnerReferenceNo": payment.partner_reference_no,
            "originalExternalId": payment.external_id,
            "refundNo": refund.refund_no,
            "partnerRefundNo": refund.partner_refund_no,
            "refundAmount": refund.amount.json(),
            "refundTime": time::format(refund.at),
        })))
    }

    pub(crate) fn command(
        &mut self,
        core: &mut Core,
        command: Command,
    ) -> Result<Outcome, CommandError> {
        let reference = match &command {
            Command::Pay { reference_no, .. }
            | Command::Fail { reference_no, .. }
            | Command::Expire { reference_no }
            | Command::Refund { reference_no, .. }
            | Command::Notify { reference_no, .. } => reference_no.clone(),
        };
        let now = core.now();
        let stored = self
            .payments
            .iter_mut()
            .find(|p| p.reference_no == reference)
            .ok_or(CommandError::NotFound)?;
        // Work on a copy, so that a refused fault changes nothing.
        let mut payment = stored.clone();
        match command {
            Command::Pay { fault, .. } => {
                payment.finish(now, SUCCESS)?;
                core.notify(notice(&payment, now, fault), fault)?;
            }
            Command::Fail { fault, .. } => {
                payment.finish(now, FAILED)?;
                core.notify(notice(&payment, now, fault), fault)?;
            }
            Command::Expire { .. } => payment.expire(now)?,
            Command::Refund { amount, .. } => {
                let amount = amount
                    .map(|a| {
                        Money::parse(&a).ok_or_else(|| {
                            CommandError::Invalid("the amount must be like 10000.00".into())
                        })
                    })
                    .transpose()?;
                let number = core.reference();
                payment
                    .add_refund(core, number, amount, None)
                    .map_err(|_| {
                        CommandError::NotAllowed(
                            "only a paid payment can be refunded, up to what is left".into(),
                        )
                    })?;
            }
            Command::Notify { fault, .. } => core.notify(notice(&payment, now, fault), fault)?,
        }
        *stored = payment;
        Ok(Outcome {
            reference_no: Some(reference),
            data: Value::Null,
        })
    }

    pub(crate) fn payments(&self, now: Millis) -> Vec<PaymentView> {
        self.payments
            .iter()
            .map(|p| {
                let status = p.status(now);
                let id = || p.reference_no.clone();
                let notify = Command::Notify {
                    reference_no: id(),
                    fault: None,
                };
                let actions = match status {
                    PENDING => vec![
                        Command::Pay {
                            reference_no: id(),
                            fault: None,
                        },
                        Command::Fail {
                            reference_no: id(),
                            fault: None,
                        },
                        Command::Expire { reference_no: id() },
                        notify,
                    ],
                    SUCCESS => vec![
                        Command::Refund {
                            reference_no: id(),
                            amount: None,
                        },
                        notify,
                    ],
                    _ => vec![notify],
                };
                let actions = actions.into_iter().map(crate::Command::Qris).collect();
                let qr = json!({ "qr_content": format!("LATIH-TEST-{}", p.reference_no) });
                p.view(Product::Qris, now, actions, qr)
            })
            .collect()
    }

    pub(crate) fn delivered(&mut self, _core: &mut Core, _sent: &Sent) {}
}
