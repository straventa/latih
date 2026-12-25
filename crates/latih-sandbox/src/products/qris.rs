//! Dynamic QRIS: generate 47, query 51, notify 52, cancel 77, refund 78.

use crate::core::{push_bounded, Core};
use crate::delivery::{Accept, Notice, Sent};
use crate::products::{status_text, Product};
use crate::snap::{Call, Fail, Route, Success, BAD_FORMAT, MISSING};
use crate::view::{Money, PaymentView};
use crate::{time, CommandError, DeliveryResult, Fault, Millis, Outcome};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;

const NOTIFY_PATH: &str = "/v1.0/qr/qr-mpm-notify";
/// How long a QR is open when the app gives no `validityPeriod`.
const OPEN_MS: u64 = 15 * 60 * 1000;
/// Refunds kept for one payment.
const MAX_REFUNDS: usize = 50;

const SUCCESS: &str = "00";
const PENDING: &str = "03";
const REFUNDED: &str = "04";
const CANCELED: &str = "05";
const FAILED: &str = "06";
const EXPIRED: &str = "08";

const NOT_FOUND: Fail = Fail(404, 1);

#[derive(Clone, Serialize, Deserialize)]
struct Refund {
    refund_no: String,
    partner_refund_no: String,
    amount: Money,
    at: Millis,
    request: Value,
}

#[derive(Clone, Serialize, Deserialize)]
struct Payment {
    reference_no: String,
    partner_reference_no: String,
    external_id: String,
    amount: Money,
    /// As stored; a pending payment is expired once `expires_at` is reached.
    status: String,
    created_at: Millis,
    expires_at: Millis,
    paid_at: Option<Millis>,
    request: Value,
    refunds: Vec<Refund>,
}

impl Payment {
    fn status(&self, now: Millis) -> &str {
        if self.status == PENDING && now >= self.expires_at {
            EXPIRED
        } else {
            &self.status
        }
    }

    fn refunded(&self) -> Money {
        Money(self.refunds.iter().map(|r| r.amount.0).sum())
    }

    fn left(&self) -> Money {
        Money(self.amount.0.saturating_sub(self.refunded().0))
    }

    /// Records a refund of `amount`, or of all that is left.
    fn refund(
        &mut self,
        core: &mut Core,
        partner_refund_no: String,
        amount: Option<Money>,
        request: Value,
    ) -> Result<Refund, Fail> {
        if self.status != SUCCESS {
            return Err(Fail(404, 0));
        }
        let left = self.left();
        let amount = amount.unwrap_or(left);
        if amount > left || amount.0 == 0 {
            return Err(Fail(404, 13));
        }
        if self.refunds.len() >= MAX_REFUNDS {
            return Err(Fail(403, 15));
        }
        let refund = Refund {
            refund_no: core.reference(),
            partner_refund_no,
            amount,
            at: core.now(),
            request,
        };
        self.refunds.push(refund.clone());
        if self.left().0 == 0 {
            self.status = REFUNDED.into();
        }
        Ok(refund)
    }

    fn pay(&mut self, now: Millis, status: &str) -> Result<(), CommandError> {
        if self.status(now) != PENDING {
            return Err(not_pending());
        }
        self.status = status.into();
        if status == SUCCESS {
            self.paid_at = Some(now);
        }
        Ok(())
    }

    /// The notification (52). A fault on a pending payment claims it was paid.
    fn notice(&self, now: Millis, fault: Option<Fault>) -> Notice {
        let status = match (self.status(now), fault) {
            (PENDING, Some(_)) => SUCCESS,
            (status, _) => status,
        };
        let mut body = json!({
            "originalReferenceNo": self.reference_no,
            "originalPartnerReferenceNo": self.partner_reference_no,
            "latestTransactionStatus": status,
            "transactionStatusDesc": status_text(status),
            "amount": self.amount.json(),
            "additionalInfo": {},
        });
        if let Some(store) = self.request.get("storeId").and_then(Value::as_str) {
            body["externalStoreId"] = store.into();
        }
        Notice {
            product: Product::Qris,
            reference: self.reference_no.clone(),
            path: NOTIFY_PATH,
            url: None,
            body,
            amount_at: Some("/amount/value"),
            status_at: Some("/latestTransactionStatus"),
            accept: Accept::Codes(vec!["2005200".into()]),
            retry: true,
        }
    }
}

fn not_pending() -> CommandError {
    CommandError::NotAllowed("the payment is no longer pending".into())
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
        if let Some(first) = self
            .payments
            .iter()
            .find(|p| p.partner_reference_no == partner)
        {
            return Err(if first.request == call.body {
                Fail(409, 1)
            } else {
                Fail(404, 18)
            });
        }
        if amount.0 > core.config.limits.max_amount {
            return Err(Fail(403, 2));
        }
        let payment = Payment {
            reference_no: core.reference(),
            partner_reference_no: partner.into(),
            external_id: call.external_id.clone(),
            amount,
            status: PENDING.into(),
            created_at: now,
            expires_at,
            paid_at: None,
            request: call.body.clone(),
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

    /// The payment named by the first `original` ID given (A35).
    fn original(&mut self, call: &Call) -> Result<&mut Payment, Fail> {
        let reference = call.text("originalReferenceNo", 64)?;
        let partner = call.text("originalPartnerReferenceNo", 64)?;
        let external = call.text("originalExternalId", 36)?;
        let found: fn(&Payment) -> &str;
        let id = if let Some(id) = reference {
            found = |p| &p.reference_no;
            id
        } else if let Some(id) = partner {
            found = |p| &p.partner_reference_no;
            id
        } else {
            found = |p| &p.external_id;
            external.ok_or(MISSING)?
        };
        self.payments
            .iter_mut()
            .rev()
            .find(|p| found(p) == id)
            .ok_or(NOT_FOUND)
    }

    fn query(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        if call.required("serviceCode", 2)? != "47" {
            return Err(BAD_FORMAT);
        }
        let now = core.now();
        let payment = self.original(call)?;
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
        let payment = self.original(call)?;
        if payment.status(now) != PENDING {
            return Err(Fail(405, 1));
        }
        if amount.is_some_and(|a| a != payment.amount) {
            return Err(Fail(404, 13));
        }
        payment.status = CANCELED.into();
        Ok(Success::ok(json!({
            "originalReferenceNo": payment.reference_no,
            "originalPartnerReferenceNo": payment.partner_reference_no,
            "originalExternalId": payment.external_id,
            "cancelTime": time::format(now),
        })))
    }

    fn refund(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        call.required("originalPartnerReferenceNo", 64)?;
        let number = call.required("partnerRefundNo", 64)?;
        let amount = call.money("refundAmount")?;
        call.text("reason", 256)?;
        let earlier = self
            .payments
            .iter()
            .flat_map(|p| &p.refunds)
            .find(|r| r.partner_refund_no == number);
        if let Some(earlier) = earlier {
            return Err(if earlier.request == call.body {
                Fail(409, 1)
            } else {
                Fail(404, 18)
            });
        }
        let payment = self.original(call)?;
        let refund = payment.refund(core, number.into(), amount, call.body.clone())?;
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
                payment.pay(now, SUCCESS)?;
                core.notify(payment.notice(now, fault), fault)?;
            }
            Command::Fail { fault, .. } => {
                payment.pay(now, FAILED)?;
                core.notify(payment.notice(now, fault), fault)?;
            }
            Command::Expire { .. } => {
                if payment.status(now) != PENDING {
                    return Err(not_pending());
                }
                payment.expires_at = now;
            }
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
                    .refund(core, number, amount, Value::Null)
                    .map_err(|_| {
                        CommandError::NotAllowed(
                            "only a paid payment can be refunded, up to what is left".into(),
                        )
                    })?;
            }
            Command::Notify { fault, .. } => core.notify(payment.notice(now, fault), fault)?,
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
                let reference_no = p.reference_no.clone();
                let id = || reference_no.clone();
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
                PaymentView {
                    product: Product::Qris,
                    partner_reference_no: p.partner_reference_no.clone(),
                    status: status.into(),
                    status_text: status_text(status).into(),
                    amount: p.amount,
                    refunded: p.refunded(),
                    created_at: time::format(p.created_at),
                    paid_at: p.paid_at.map(time::format),
                    expires_at: Some(time::format(p.expires_at)),
                    actions: actions.into_iter().map(crate::Command::Qris).collect(),
                    details: json!({ "qr_content": format!("LATIH-TEST-{reference_no}") }),
                    reference_no,
                }
            })
            .collect()
    }

    pub(crate) fn delivered(&mut self, _core: &mut Core, _sent: &Sent, _result: &DeliveryResult) {}
}
