//! E-wallet and direct debit, redirect flow: payment 54, status 55, notify 56,
//! cancel 57, refund 58.

use crate::core::{push_bounded, Core};
use crate::delivery::{Accept, Notice, Sent};
use crate::products::payment::{self, fingerprint, Payment, Record, FAILED, PENDING, SUCCESS};
use crate::products::{status_text, Product};
use crate::snap::{Call, Fail, Route, Success, BAD_FORMAT, MISSING};
use crate::view::{Money, PaymentView};
use crate::{time, CommandError, Fault, Millis, Outcome};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;

const NOTIFY_PATH: &str = "/v1.0/debit/notify";
/// How long a payment is open when the app gives no `validUpTo` (A16).
const OPEN_MS: u64 = 15 * 60 * 1000;

#[derive(Clone, Serialize, Deserialize)]
struct Order {
    payment: Payment,
    /// `PAY_RETURN`, where the approval page may send the customer.
    return_url: Option<String>,
    /// `PAY_NOTIFY`, which wins over the callback address (A22).
    notify_url: Option<String>,
}

impl Record for Order {
    fn payment(&self) -> &Payment {
        &self.payment
    }

    fn payment_mut(&mut self) -> &mut Payment {
        &mut self.payment
    }
}

/// The `PAY_RETURN` and `PAY_NOTIFY` addresses of `urlParams`, the first of
/// each.
fn url_params(call: &Call) -> Result<(Option<String>, Option<String>), Fail> {
    let entries = match call.body.get("urlParams") {
        None | Some(Value::Null) => return Ok((None, None)),
        Some(Value::Array(entries)) => entries,
        Some(_) => return Err(BAD_FORMAT),
    };
    let (mut back, mut notify) = (None, None);
    for entry in entries {
        if !entry.is_object() {
            return Err(BAD_FORMAT);
        }
        let entry = Call {
            body: entry.clone(),
            external_id: String::new(),
        };
        let url = entry.required("url", 512)?;
        if !matches!(entry.required("isDeeplink", 1)?, "Y" | "N") {
            return Err(BAD_FORMAT);
        }
        let slot = match entry.required("type", 32)? {
            "PAY_RETURN" => &mut back,
            "PAY_NOTIFY" => &mut notify,
            _ => return Err(BAD_FORMAT),
        };
        slot.get_or_insert_with(|| url.to_string());
    }
    Ok((back, notify))
}

/// The notification (56). A fault on a pending payment claims it was paid.
fn notice(order: &Order, now: Millis, fault: Option<Fault>) -> Notice {
    let payment = &order.payment;
    let status = match (payment.status(now), fault) {
        (PENDING, Some(_)) => SUCCESS,
        (status, _) => status,
    };
    let mut body = json!({
        "originalReferenceNo": payment.reference_no,
        "originalPartnerReferenceNo": payment.partner_reference_no,
        "originalExternalId": payment.external_id,
        "latestTransactionStatus": status,
        "transactionStatusDesc": status_text(status),
        "amount": payment.amount.json(),
        "createdTime": time::format(payment.created_at),
        "additionalInfo": {},
    });
    if let Some(at) = payment.paid_at {
        body["finishedTime"] = time::format(at).into();
    }
    if let Some(store) = &payment.store_id {
        body["externalStoreId"] = store.as_str().into();
    }
    Notice {
        product: Product::Debit,
        reference: payment.reference_no.clone(),
        path: NOTIFY_PATH,
        url: order.notify_url.clone(),
        body,
        amount_at: Some("/amount/value"),
        status_at: Some("/latestTransactionStatus"),
        accept: Accept::Codes(vec!["2005600".into()]),
        retry: true,
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct State {
    orders: VecDeque<Order>,
}

/// Actions on one payment, named by its `referenceNo`. `approve` and `reject`
/// are what the customer does on the approval page: their outcome has
/// `data.return_url` when the app gave a `PAY_RETURN` address that may be used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Command {
    Approve {
        reference_no: String,
        #[serde(default)]
        fault: Option<Fault>,
    },
    Reject {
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
            path: "/v1.0/debit/payment-host-to-host",
            service: "54",
            run: State::create,
        },
        Route {
            method: "POST",
            path: "/v1.0/debit/status",
            service: "55",
            run: State::query,
        },
        Route {
            method: "POST",
            path: "/v1.0/debit/cancel",
            service: "57",
            run: State::cancel,
        },
        Route {
            method: "POST",
            path: "/v1.0/debit/refund",
            service: "58",
            run: State::refund,
        },
    ];

    fn create(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let partner = call.required("partnerReferenceNo", 64)?;
        let amount = call.money("amount")?.ok_or(MISSING)?;
        if amount.0 == 0 {
            return Err(BAD_FORMAT);
        }
        for (name, max) in [
            ("bankCardToken", 128),
            ("chargeToken", 40),
            ("otp", 8),
            ("otpTrxCode", 2),
            ("merchantId", 64),
            ("subMerchantId", 32),
            ("terminalId", 64),
            ("journeyId", 64),
            ("pointOfInitiation", 20),
            ("feeType", 25),
            ("disabledPayMethods", 64),
        ] {
            call.text(name, max)?;
        }
        let store_id = call.text("externalStoreId", 64)?.map(str::to_string);
        let (return_url, notify_url) = url_params(call)?;
        if notify_url
            .as_deref()
            .is_some_and(|url| !core.config.allows_target(url))
        {
            return Err(BAD_FORMAT);
        }
        let now = core.now();
        let expires_at = match call.time("validUpTo")? {
            Some(at) if at <= now => return Err(BAD_FORMAT),
            Some(at) => at,
            None => now.saturating_add(OPEN_MS),
        };
        payment::unused(&self.orders, partner, call)?;
        if amount.0 > core.config.limits.max_amount {
            return Err(Fail(403, 2));
        }
        let payment = Payment {
            reference_no: core.reference(),
            partner_reference_no: partner.into(),
            external_id: call.external_id.clone(),
            amount,
            request_hash: fingerprint(call),
            store_id,
            status: PENDING.into(),
            created_at: now,
            expires_at: Some(expires_at),
            paid_at: None,
            refunds: Vec::new(),
        };
        let public_url = core.config.public_url.trim_end_matches('/');
        let body = json!({
            "referenceNo": payment.reference_no,
            "partnerReferenceNo": partner,
            "webRedirectUrl": format!("{public_url}/pay/{}", payment.reference_no),
        });
        let order = Order {
            payment,
            return_url,
            notify_url,
        };
        let max = core.config.limits.max_payments;
        push_bounded(&mut self.orders, order, max);
        Ok(Success::ok(body))
    }

    fn query(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        if call.required("serviceCode", 2)? != "54" {
            return Err(BAD_FORMAT);
        }
        let now = core.now();
        let payment = &payment::original(&mut self.orders, call)?.payment;
        let status = payment.status(now);
        let mut body = json!({
            "originalReferenceNo": payment.reference_no,
            "originalPartnerReferenceNo": payment.partner_reference_no,
            "originalExternalId": payment.external_id,
            "serviceCode": "54",
            "latestTransactionStatus": status,
            "transactionStatusDesc": status_text(status),
            "transAmount": payment.amount.json(),
        });
        if let Some(at) = payment.paid_at {
            body["paidTime"] = time::format(at).into();
        }
        if !payment.refunds.is_empty() {
            let history = payment.refunds.iter().map(|r| {
                json!({
                    "refundNo": r.refund_no,
                    "partnerRefundNo": r.partner_refund_no,
                    "refundAmount": r.amount.json(),
                    "refundStatus": SUCCESS,
                    "refundDate": time::format(r.at),
                })
            });
            body["refundHistory"] = history.collect();
        }
        Ok(Success::ok(body))
    }

    fn cancel(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        call.required("originalPartnerReferenceNo", 64)?;
        call.text("reason", 256)?;
        let amount = call.money("amount")?;
        let now = core.now();
        let payment = &mut payment::original(&mut self.orders, call)?.payment;
        payment.cancel(now, amount)?;
        Ok(Success::ok(json!({
            "originalReferenceNo": payment.reference_no,
            "originalPartnerReferenceNo": payment.partner_reference_no,
            "originalExternalId": payment.external_id,
            "cancelTime": time::format(now),
        })))
    }

    fn refund(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let (order, refund) = payment::refund(&mut self.orders, core, call)?;
        Ok(Success::ok(json!({
            "originalReferenceNo": order.payment.reference_no,
            "originalPartnerReferenceNo": order.payment.partner_reference_no,
            "originalExternalId": order.payment.external_id,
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
            Command::Approve { reference_no, .. }
            | Command::Reject { reference_no, .. }
            | Command::Expire { reference_no }
            | Command::Refund { reference_no, .. }
            | Command::Notify { reference_no, .. } => reference_no.clone(),
        };
        let now = core.now();
        let stored = self
            .orders
            .iter_mut()
            .find(|o| o.payment.reference_no == reference)
            .ok_or(CommandError::NotFound)?;
        // Work on a copy, so that a refused fault changes nothing.
        let mut order = stored.clone();
        let mut data = Value::Null;
        match command {
            Command::Approve { fault, .. } => {
                order.payment.finish(now, SUCCESS)?;
                core.notify(notice(&order, now, fault), fault)?;
                data = order.customer_return(core);
            }
            Command::Reject { fault, .. } => {
                order.payment.finish(now, FAILED)?;
                core.notify(notice(&order, now, fault), fault)?;
                data = order.customer_return(core);
            }
            Command::Expire { .. } => order.payment.expire(now)?,
            Command::Refund { amount, .. } => {
                let amount = amount
                    .map(|a| {
                        Money::parse(&a).ok_or_else(|| {
                            CommandError::Invalid("the amount must be like 10000.00".into())
                        })
                    })
                    .transpose()?;
                let number = core.reference();
                order
                    .payment
                    .add_refund(core, number, amount, None)
                    .map_err(|_| {
                        CommandError::NotAllowed(
                            "only a paid payment can be refunded, up to what is left".into(),
                        )
                    })?;
            }
            Command::Notify { fault, .. } => core.notify(notice(&order, now, fault), fault)?,
        }
        *stored = order;
        Ok(Outcome {
            reference_no: Some(reference),
            data,
        })
    }

    pub(crate) fn payments(&self, now: Millis) -> Vec<PaymentView> {
        self.orders
            .iter()
            .map(|o| {
                let payment = &o.payment;
                let id = || payment.reference_no.clone();
                let notify = Command::Notify {
                    reference_no: id(),
                    fault: None,
                };
                let actions = match payment.status(now) {
                    PENDING => vec![
                        Command::Approve {
                            reference_no: id(),
                            fault: None,
                        },
                        Command::Reject {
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
                let actions = actions.into_iter().map(crate::Command::Debit).collect();
                payment.view(Product::Debit, now, actions, json!({}))
            })
            .collect()
    }

    pub(crate) fn delivered(&mut self, _core: &mut Core, _sent: &Sent) {}
}

impl Order {
    /// The outcome data that sends the customer back. An address the config
    /// does not allow is left out, so that the page is never an open redirect.
    fn customer_return(&self, core: &Core) -> Value {
        let url = self.return_url.as_deref();
        match url.filter(|url| core.config.allows_target(url)) {
            Some(url) => json!({ "return_url": url }),
            None => Value::Null,
        }
    }
}
