//! Account inquiry 15 and 16, intrabank transfer 17, interbank transfer 18,
//! status 36, and the notification Latih sends (A18). The beneficiary account
//! number chooses the result: see `docs/test-accounts.md`.

use crate::core::{push_bounded, Core};
use crate::delivery::{Accept, Notice, Sent};
use crate::products::payment::{self, fingerprint, Payment, Record, FAILED, PENDING, SUCCESS};
use crate::products::{status_text, Product};
use crate::snap::{Call, Fail, Route, Success, BAD_FORMAT, MISSING};
use crate::view::PaymentView;
use crate::{CommandError, Fault, Millis, NextReply, Outcome};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;

const NOTIFY_PATH: &str = "/v1.0/transfer/notify";
const ACCOUNT_NAME: &str = "Latih Test Account";
const BANK_NAME: &str = "LATIH TEST BANK";
/// How long the reply to the timeout account is held back.
const TIMEOUT_DELAY_MS: u64 = 30_000;
const INVALID_ACCOUNT: Fail = Fail(404, 11);

/// What a beneficiary account number stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Account {
    /// Exists; a transfer waits for a command.
    Open,
    Success,
    PendingThenSuccess,
    PendingThenFailed,
    Closed,
    NoFunds,
    Timeout,
    Invalid,
}

impl Account {
    fn of(number: &str) -> Account {
        match number {
            "8000000000" => Account::Success,
            "8000000002" => Account::PendingThenSuccess,
            "8000000004" => Account::PendingThenFailed,
            "8000000006" => Account::Closed,
            "8000000008" => Account::NoFunds,
            "8000000010" => Account::Timeout,
            // An even last digit exists (A23).
            _ if number.ends_with(['0', '2', '4', '6', '8']) => Account::Open,
            _ => Account::Invalid,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Transfer {
    /// `store_id`, `expires_at` and `refunds` are not used.
    payment: Payment,
    /// `17` or `18`.
    service: String,
    source: String,
    beneficiary: String,
    bank_code: Option<String>,
    /// `transactionDate` as the app wrote it.
    date: String,
    /// The status that the next status query leads to.
    then: Option<String>,
}

impl Record for Transfer {
    fn payment(&self) -> &Payment {
        &self.payment
    }

    fn payment_mut(&mut self) -> &mut Payment {
        &mut self.payment
    }
}

impl Transfer {
    /// The notification. A fault on a pending transfer claims it succeeded.
    fn notice(&self, now: Millis, fault: Option<Fault>) -> Notice {
        let status = match (self.payment.status(now), fault) {
            (PENDING, Some(_)) => SUCCESS,
            (status, _) => status,
        };
        let mut body = json!({
            "originalReferenceNo": self.payment.reference_no,
            "originalPartnerReferenceNo": self.payment.partner_reference_no,
            // The outcome is in `additionalInfo`, also for a failure (A18).
            "responseCode": "2000000",
            "responseMessage": "Successful",
            "amount": self.payment.amount.json(),
            "beneficiaryAccountNo": self.beneficiary,
            "sourceAccountNo": self.source,
            "additionalInfo": {
                "latestTransactionStatus": status,
                "transactionStatusDesc": status_text(status),
            },
        });
        if let Some(code) = &self.bank_code {
            body["beneficiaryBankCode"] = code.as_str().into();
        }
        Notice {
            product: Product::Transfer,
            reference: self.payment.reference_no.clone(),
            path: NOTIFY_PATH,
            url: None,
            body,
            amount_at: Some("/amount/value"),
            status_at: Some("/additionalInfo/latestTransactionStatus"),
            accept: Accept::AnyOk,
            retry: true,
        }
    }

    /// Ends a pending transfer and tells the app.
    fn finish(
        &mut self,
        core: &mut Core,
        status: &str,
        fault: Option<Fault>,
    ) -> Result<(), CommandError> {
        let now = core.now();
        self.payment.finish(now, status)?;
        core.notify(self.notice(now, fault), fault)
    }
}

/// The `partnerReferenceNo` of an inquiry, sent back with a new `referenceNo`.
fn inquiry(core: &mut Core, call: &Call, mut body: Value) -> Result<Success, Fail> {
    body["referenceNo"] = core.reference().into();
    if let Some(partner) = call.text("partnerReferenceNo", 64)? {
        body["partnerReferenceNo"] = partner.into();
    }
    body["beneficiaryAccountName"] = ACCOUNT_NAME.into();
    body["currency"] = "IDR".into();
    Ok(Success::ok(body))
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct State {
    transfers: VecDeque<Transfer>,
}

/// Actions on one transfer, named by its `referenceNo`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Command {
    Complete {
        reference_no: String,
        #[serde(default)]
        fault: Option<Fault>,
    },
    Fail {
        reference_no: String,
        #[serde(default)]
        fault: Option<Fault>,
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
            path: "/v1.0/account-inquiry-internal",
            service: "15",
            run: State::internal_inquiry,
        },
        Route {
            method: "POST",
            path: "/v1.0/account-inquiry-external",
            service: "16",
            run: State::external_inquiry,
        },
        Route {
            method: "POST",
            path: "/v1.0/transfer-intrabank",
            service: "17",
            run: State::intrabank,
        },
        Route {
            method: "POST",
            path: "/v1.0/transfer-interbank",
            service: "18",
            run: State::interbank,
        },
        Route {
            method: "POST",
            path: "/v1.0/transfer/status",
            service: "36",
            run: State::status,
        },
    ];

    fn internal_inquiry(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let number = call.required("beneficiaryAccountNo", 34)?;
        match Account::of(number) {
            Account::Invalid => return Err(INVALID_ACCOUNT),
            Account::Closed => return Err(Fail(403, 18)),
            _ => {}
        }
        inquiry(core, call, json!({ "beneficiaryAccountNo": number }))
    }

    fn external_inquiry(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let code = call.required("beneficiaryBankCode", 11)?;
        let number = call.required("beneficiaryAccountNo", 34)?;
        // Service 16 has no "inactive account" code.
        if matches!(Account::of(number), Account::Invalid | Account::Closed) {
            return Err(INVALID_ACCOUNT);
        }
        let body = json!({
            "beneficiaryAccountNo": number,
            "beneficiaryBankCode": code,
            "beneficiaryBankName": BANK_NAME,
        });
        inquiry(core, call, body)
    }

    fn intrabank(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        self.transfer(core, call, "17")
    }

    fn interbank(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        call.required("beneficiaryAccountName", 100)?;
        call.required("beneficiaryBankCode", 11)?;
        call.text("beneficiaryAddress", 100)?;
        call.text("beneficiaryBankName", 50)?;
        self.transfer(core, call, "18")
    }

    /// What intrabank and interbank transfers share.
    fn transfer(&mut self, core: &mut Core, call: &Call, service: &str) -> Result<Success, Fail> {
        let partner = call.required("partnerReferenceNo", 64)?;
        let amount = call.money("amount")?.ok_or(MISSING)?;
        if amount.0 == 0 {
            return Err(BAD_FORMAT);
        }
        let beneficiary = call.required("beneficiaryAccountNo", 34)?;
        let source = call.required("sourceAccountNo", 19)?;
        let date = call.required("transactionDate", 25)?;
        call.time("transactionDate")?;
        for (name, max) in [
            ("beneficiaryEmail", 50),
            ("currency", 3),
            ("feeType", 25),
            ("remark", 50),
        ] {
            call.text(name, max)?;
        }
        let customer = call.text("customerReference", 30)?;
        payment::unused(&self.transfers, partner, call)?;
        if amount.0 > core.config.limits.max_amount {
            return Err(Fail(403, 2));
        }
        let account = Account::of(beneficiary);
        match account {
            Account::Invalid => return Err(INVALID_ACCOUNT),
            Account::Closed => return Err(Fail(403, 18)),
            Account::NoFunds => return Err(Fail(403, 14)),
            _ => {}
        }
        let then = match account {
            Account::PendingThenSuccess => Some(SUCCESS),
            Account::PendingThenFailed => Some(FAILED),
            _ => None,
        };
        let bank_code = match service {
            "18" => call.text("beneficiaryBankCode", 11)?,
            _ => None,
        };
        let mut transfer = Transfer {
            payment: Payment {
                reference_no: core.reference(),
                partner_reference_no: partner.into(),
                external_id: call.external_id.clone(),
                request_hash: fingerprint(call),
                store_id: None,
                amount,
                status: PENDING.into(),
                created_at: core.now(),
                expires_at: None,
                paid_at: None,
                refunds: Vec::new(),
            },
            service: service.into(),
            source: source.into(),
            beneficiary: beneficiary.into(),
            bank_code: bank_code.map(str::to_string),
            date: date.into(),
            then: then.map(str::to_string),
        };
        let mut body = json!({
            "referenceNo": transfer.payment.reference_no,
            "partnerReferenceNo": partner,
            "amount": amount.json(),
            "beneficiaryAccountNo": beneficiary,
            "currency": "IDR",
            "sourceAccountNo": source,
            "transactionDate": date,
        });
        if let Some(customer) = customer {
            body["customerReference"] = customer.into();
        }
        if let Some(code) = bank_code {
            body["beneficiaryBankCode"] = code.into();
        }
        if account == Account::Success {
            // A new transfer is pending and there is no fault: this cannot fail.
            let _ = transfer.finish(core, SUCCESS, None);
        }
        if account == Account::Timeout {
            core.next_reply = Some(NextReply::Timeout {
                delay_ms: TIMEOUT_DELAY_MS,
            });
        }
        let max = core.config.limits.max_payments;
        push_bounded(&mut self.transfers, transfer, max);
        Ok(Success {
            status: core.config.transfer_accept_status,
            ..Success::ok(body)
        })
    }

    fn status(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let service = call.required("serviceCode", 2)?;
        if !["17", "18"].contains(&service) {
            return Err(BAD_FORMAT);
        }
        let now = core.now();
        let transfer = payment::original(&mut self.transfers, call)?;
        if transfer.service != service {
            return Err(Fail(404, 1));
        }
        let payment = &transfer.payment;
        let status = payment.status(now);
        let mut body = json!({
            "originalReferenceNo": payment.reference_no,
            "originalPartnerReferenceNo": payment.partner_reference_no,
            "originalExternalId": payment.external_id,
            "serviceCode": service,
            "transactionDate": transfer.date,
            "amount": payment.amount.json(),
            "beneficiaryAccountNo": transfer.beneficiary,
            "currency": "IDR",
            "referenceNumber": payment.reference_no,
            "sourceAccountNo": transfer.source,
            "latestTransactionStatus": status,
            "transactionStatusDesc": status_text(status),
        });
        if let Some(code) = &transfer.bank_code {
            body["beneficiaryBankCode"] = code.as_str().into();
        }
        // This query still says pending; the transfer ends right after it.
        if let Some(then) = transfer.then.take() {
            // Refused if a command ended the transfer first.
            let _ = transfer.finish(core, &then, None);
        }
        Ok(Success::ok(body))
    }

    pub(crate) fn command(
        &mut self,
        core: &mut Core,
        command: Command,
    ) -> Result<Outcome, CommandError> {
        let reference = match &command {
            Command::Complete { reference_no, .. }
            | Command::Fail { reference_no, .. }
            | Command::Notify { reference_no, .. } => reference_no.clone(),
        };
        let stored = self
            .transfers
            .iter_mut()
            .find(|t| t.payment.reference_no == reference)
            .ok_or(CommandError::NotFound)?;
        // Work on a copy, so that a refused fault changes nothing.
        let mut transfer = stored.clone();
        match command {
            Command::Complete { fault, .. } => transfer.finish(core, SUCCESS, fault)?,
            Command::Fail { fault, .. } => transfer.finish(core, FAILED, fault)?,
            Command::Notify { fault, .. } => {
                core.notify(transfer.notice(core.now(), fault), fault)?
            }
        }
        *stored = transfer;
        Ok(Outcome {
            reference_no: Some(reference),
            data: Value::Null,
        })
    }

    pub(crate) fn payments(&self, now: Millis) -> Vec<PaymentView> {
        self.transfers
            .iter()
            .map(|t| {
                let id = || t.payment.reference_no.clone();
                let mut actions = Vec::new();
                if t.payment.status(now) == PENDING {
                    actions.push(Command::Complete {
                        reference_no: id(),
                        fault: None,
                    });
                    actions.push(Command::Fail {
                        reference_no: id(),
                        fault: None,
                    });
                }
                actions.push(Command::Notify {
                    reference_no: id(),
                    fault: None,
                });
                let actions = actions.into_iter().map(crate::Command::Transfer).collect();
                let details = json!({
                    "service_code": t.service,
                    "source_account_no": t.source,
                    "beneficiary_account_no": t.beneficiary,
                    "beneficiary_bank_code": t.bank_code,
                });
                t.payment.view(Product::Transfer, now, actions, details)
            })
            .collect()
    }

    pub(crate) fn delivered(&mut self, _core: &mut Core, _sent: &Sent) {}
}
