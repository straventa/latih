//! Virtual accounts: status 26, create 27, update 28, update status 29,
//! inquiry 30 and delete 31 from the app; bill inquiry 24 and payment 25 to it.
//! The app creates a number, or it holds the bills and is asked about them.

use crate::core::{push_bounded, Core};
use crate::delivery::{Accept, Notice, Sent};
use crate::products::payment::{
    self, fingerprint, not_pending, Payment, Record, CANCELED, EXPIRED, FAILED, PENDING, SUCCESS,
};
use crate::products::Product;
use crate::snap::{Call, Fail, Route, Success, BAD_FORMAT, MISSING};
use crate::view::{Money, PaymentView};
use crate::{time, CommandError, Fault, Millis, Outcome};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;

const INQUIRY_PATH: &str = "/v1.0/transfer-va/inquiry";
const PAYMENT_PATH: &str = "/v1.0/transfer-va/payment";
/// How long a number or a bill is open when no time is given (A16).
const OPEN_MS: u64 = 24 * 60 * 60 * 1000;
/// The bill inquiry is waiting for the app.
const INITIATED: &str = "01";
const REJECTED: &str = "09";
/// Bytes of `billDetails` and `freeTexts` together, as JSON (A38).
const LIST_BYTES: usize = 4096;

const NOT_FOUND: Fail = Fail(404, 1);
const NO_ACCOUNT: Fail = Fail(404, 12);
const BAD_AMOUNT: Fail = Fail(404, 13);

/// What a number is about: given by create and update, or by the app's bill.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Bill {
    name: String,
    email: Option<String>,
    phone: Option<String>,
    /// `virtualAccountTrxType` (A39).
    kind: char,
    total: Option<Money>,
    fee: Option<Money>,
    details: Option<Value>,
    texts: Option<Value>,
}

/// An array of at most `max` objects, kept as it came.
fn list(call: &Call, name: &str, max: usize) -> Result<Option<Value>, Fail> {
    match call.body.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) if items.len() <= max && items.iter().all(Value::is_object) => {
            Ok(Some(Value::Array(items.clone())))
        }
        Some(_) => Err(BAD_FORMAT),
    }
}

impl Bill {
    fn read(call: &Call, max_amount: u64) -> Result<Bill, Fail> {
        let total = call.money("totalAmount")?;
        let kind = match call.text("virtualAccountTrxType", 1)? {
            None if total.is_some() => 'C',
            None => 'O',
            Some(letter) => letter.chars().next().ok_or(BAD_FORMAT)?,
        };
        if !"COIMLNX".contains(kind) {
            return Err(BAD_FORMAT);
        }
        if kind != 'O' && total.is_none() {
            return Err(MISSING);
        }
        if total.is_some_and(|t| t.0 == 0 || t.0 > max_amount) {
            return Err(BAD_AMOUNT);
        }
        let details = list(call, "billDetails", 24)?;
        let texts = list(call, "freeTexts", 25)?;
        let size: usize = [&details, &texts]
            .into_iter()
            .flatten()
            .map(|v| v.to_string().len())
            .sum();
        if size > LIST_BYTES {
            return Err(BAD_FORMAT);
        }
        let owned = |name, max| call.text(name, max).map(|v| v.map(str::to_string));
        Ok(Bill {
            name: owned("virtualAccountName", 255)?.ok_or(MISSING)?,
            email: owned("virtualAccountEmail", 255)?,
            phone: owned("virtualAccountPhone", 30)?,
            kind,
            total,
            fee: call.money("feeAmount")?,
            details,
            texts,
        })
    }

    /// Writes the fields that are known into a `virtualAccountData`.
    fn write(&self, data: &mut Map<String, Value>) {
        let fields = [
            ("virtualAccountName", Some(json!(self.name))),
            (
                "virtualAccountEmail",
                self.email.as_deref().map(Value::from),
            ),
            (
                "virtualAccountPhone",
                self.phone.as_deref().map(Value::from),
            ),
            ("totalAmount", self.total.map(Money::json)),
            ("billDetails", self.details.clone()),
            ("freeTexts", self.texts.clone()),
            ("virtualAccountTrxType", Some(json!(self.kind.to_string()))),
            ("feeAmount", self.fee.map(Money::json)),
        ];
        for (name, value) in fields {
            if let Some(value) = value {
                data.insert(name.into(), value);
            }
        }
    }
}

/// One payment into a number.
#[derive(Clone, Serialize, Deserialize)]
struct Paid {
    /// `paymentRequestId`.
    id: String,
    amount: Money,
    at: Millis,
    /// `paymentFlagStatus` in the app's answer.
    app_flag: Option<String>,
    /// The app said success without a `paymentFlagStatus` (A10).
    no_flag: bool,
    rejected: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Account {
    /// `partner_reference_no` is the `trxId`, or the `inquiryRequestId`.
    /// `amount` is not used: see `bill.total`.
    payment: Payment,
    /// Padded to 8 characters (A11).
    partner: String,
    customer: String,
    /// Created by the app, not found by a bill inquiry.
    created: bool,
    bill: Bill,
    paid: Vec<Paid>,
    /// A payment was taken once, even if it was forgotten since.
    #[serde(default)]
    had_payment: bool,
    /// Why the bill inquiry failed.
    reason: Option<String>,
}

impl Record for Account {
    fn payment(&self) -> &Payment {
        &self.payment
    }

    fn payment_mut(&mut self) -> &mut Payment {
        &mut self.payment
    }
}

fn pad(partner: &str) -> String {
    format!("{:>8}", partner.trim_start())
}

fn digits(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && text.bytes().all(|b| b.is_ascii_digit())
}

/// The three parts of a number, as the app wrote them.
struct Number<'a> {
    partner: &'a str,
    customer: &'a str,
    account: &'a str,
}

impl<'a> Number<'a> {
    fn read(call: &'a Call) -> Result<Number<'a>, Fail> {
        let number = Number {
            partner: call.required("partnerServiceId", 8)?,
            customer: call.required("customerNo", 20)?,
            account: call.required("virtualAccountNo", 28)?,
        };
        let joined = format!("{}{}", number.partner.trim_start(), number.customer);
        if !digits(number.customer, 20) || number.account.trim_start() != joined {
            return Err(BAD_FORMAT);
        }
        Ok(number)
    }

    fn write(&self, data: &mut Map<String, Value>) {
        data.insert("partnerServiceId".into(), self.partner.into());
        data.insert("customerNo".into(), self.customer.into());
        data.insert("virtualAccountNo".into(), self.account.into());
    }
}

fn answer(data: Map<String, Value>) -> Result<Success, Fail> {
    Ok(Success::ok(json!({ "virtualAccountData": data })))
}

/// Refuses a change to a number that is paid or expired.
fn open(status: &str) -> Result<(), Fail> {
    match status {
        SUCCESS => Err(Fail(404, 14)),
        EXPIRED => Err(Fail(404, 19)),
        _ => Ok(()),
    }
}

impl Account {
    fn is(&self, partner: &str, customer: &str) -> bool {
        self.partner.trim_start() == partner.trim_start() && self.customer == customer
    }

    fn account_no(&self) -> String {
        format!("{}{}", self.partner, self.customer)
    }

    /// The total of the accepted payments.
    fn total_paid(&self) -> Money {
        let accepted = self.paid.iter().filter(|p| !p.rejected);
        Money(accepted.map(|p| p.amount.0).sum())
    }

    /// The `virtualAccountData` of the answers 27 to 30.
    fn data(&self, number: &Number) -> Map<String, Value> {
        let mut data = Map::new();
        number.write(&mut data);
        self.bill.write(&mut data);
        data.insert("trxId".into(), json!(self.payment.partner_reference_no));
        if let Some(at) = self.payment.expires_at {
            data.insert("expiredDate".into(), time::format(at).into());
        }
        if let Some(at) = self.payment.paid_at {
            data.insert("paymentDate".into(), time::format(at).into());
        }
        data
    }

    /// The amount a customer may pay now (A39). Without one, what is asked.
    fn amount(&self, given: Option<Money>, max: u64) -> Result<Money, CommandError> {
        let total = self.bill.total;
        let left = total.map(|t| Money(t.0.saturating_sub(self.total_paid().0)));
        let asked = if self.bill.kind == 'I' { left } else { total };
        let amount = given
            .or(asked)
            .ok_or_else(|| CommandError::Invalid("an amount is needed".into()))?;
        let fits = match (self.bill.kind, total, left) {
            ('C', Some(total), _) => amount == total,
            ('I', _, Some(left)) => amount <= left,
            ('M' | 'N', Some(total), _) => amount >= total,
            ('L' | 'X', Some(total), _) => amount <= total,
            _ => true,
        };
        if !fits || amount.0 == 0 || amount.0 > max {
            return Err(CommandError::Invalid(format!(
                "the amount does not fit a number of type {}",
                self.bill.kind
            )));
        }
        Ok(amount)
    }

    /// Takes a payment. The numbers paid many times stay open.
    fn pay(&mut self, core: &mut Core, amount: Money) -> Result<(), CommandError> {
        let now = core.now();
        if self.payment.status(now) != PENDING {
            return Err(not_pending());
        }
        if self.paid.len() >= core.config.limits.max_refunds {
            let why = "this number holds no more payments";
            return Err(CommandError::NotAllowed(why.into()));
        }
        // The first one has the ID of the number, as its callbacks show it.
        let id = if self.had_payment {
            core.reference()
        } else {
            self.payment.reference_no.clone()
        };
        self.had_payment = true;
        self.paid.push(Paid {
            id,
            amount,
            at: now,
            app_flag: None,
            no_flag: false,
            rejected: false,
        });
        self.payment.paid_at = Some(now);
        let complete = match self.bill.kind {
            'N' | 'X' => false,
            'I' => Some(self.total_paid()) >= self.bill.total,
            _ => true,
        };
        if complete {
            self.payment.status = SUCCESS.into();
        }
        Ok(())
    }

    /// The payment call (25) for `paid`, which is the same each time.
    fn payment_notice(&self, paid: &Paid) -> Notice {
        let mut data = Map::new();
        self.bill.write(&mut data);
        for name in ["virtualAccountTrxType", "feeAmount"] {
            data.remove(name);
        }
        data.insert("partnerServiceId".into(), json!(self.partner));
        data.insert("customerNo".into(), json!(self.customer));
        data.insert("virtualAccountNo".into(), self.account_no().into());
        if self.created {
            data.insert("trxId".into(), json!(self.payment.partner_reference_no));
        }
        let before = self.paid.iter().take_while(|p| p.id != paid.id);
        let before: u64 = before.filter(|p| !p.rejected).map(|p| p.amount.0).sum();
        data.insert("paymentRequestId".into(), json!(paid.id));
        data.insert("paidAmount".into(), paid.amount.json());
        let cumulative = Money(before.saturating_add(paid.amount.0));
        data.insert("cumulativePaymentAmount".into(), cumulative.json());
        data.insert("trxDateTime".into(), time::format(paid.at).into());
        let codes = ["2002500", "2022500", "4042518"];
        Notice {
            product: Product::Va,
            reference: paid.id.clone(),
            path: PAYMENT_PATH,
            url: None,
            body: Value::Object(data),
            accept: Accept::Codes(codes.map(String::from).to_vec()),
            retry: true,
        }
    }

    /// The bill inquiry (24). `keyed` is the amount the customer keyed in.
    fn inquiry_notice(&self, keyed: Option<Money>) -> Notice {
        let mut body = json!({
            "partnerServiceId": self.partner,
            "customerNo": self.customer,
            "virtualAccountNo": self.account_no(),
            "trxDateInit": time::format(self.payment.created_at),
            "inquiryRequestId": self.payment.reference_no,
        });
        if let Some(amount) = keyed {
            body["amount"] = amount.json();
        }
        Notice {
            product: Product::Va,
            reference: self.payment.reference_no.clone(),
            path: INQUIRY_PATH,
            url: None,
            body,
            accept: Accept::Codes(vec!["2002400".into()]),
            // A customer is waiting.
            retry: false,
        }
    }

    /// The app's answer to the bill inquiry. Only the first one counts.
    fn take_bill(&mut self, core: &Core, sent: &Sent) {
        if self.payment.status != INITIATED {
            return;
        }
        let body = sent.answer.as_ref().map(|(_, body)| body);
        let data = body.map(|b| &b["virtualAccountData"]);
        // A10: an empty `inquiryStatus` is a failure.
        let found = data.filter(|d| sent.succeeded && d["inquiryStatus"] == "00");
        let bill = found.map(|data| {
            let call = Call {
                body: data.clone(),
                external_id: String::new(),
            };
            Bill::read(&call, core.config.limits.max_amount)
        });
        match bill {
            Some(Ok(bill)) => {
                self.bill = bill;
                self.payment.status = PENDING.into();
                self.payment.expires_at = Some(
                    core.now()
                        .saturating_add(core.open_ms(Product::Va, OPEN_MS)),
                );
            }
            other => {
                let reason = data.and_then(|d| d["inquiryReason"]["english"].as_str());
                let reason = match (other, reason) {
                    (Some(_), _) => "the bill in the answer is not valid",
                    (None, Some(reason)) => reason,
                    (None, None) => "the app gave no bill",
                };
                self.reason = Some(reason.chars().take(64).collect());
                self.payment.status = FAILED.into();
            }
        }
    }

    /// The app's answer to a payment call. Only `01` changes the payment (A40).
    fn take_flag(&mut self, sent: &Sent) {
        let Some((_, body)) = sent.answer.as_ref().filter(|_| sent.succeeded) else {
            return;
        };
        let Some(paid) = self.paid.iter_mut().find(|p| p.id == sent.reference) else {
            return;
        };
        if paid.rejected {
            return;
        }
        let flag = body["virtualAccountData"]["paymentFlagStatus"]
            .as_str()
            .filter(|flag| (1..=2).contains(&flag.len()));
        let code = body["responseCode"].as_str();
        paid.no_flag = flag.is_none() && code == Some("2002500");
        let assumed = if code == Some("2022500") {
            PENDING
        } else {
            SUCCESS
        };
        let flag = flag.unwrap_or(assumed);
        paid.app_flag = Some(flag.into());
        if flag != "01" {
            return;
        }
        paid.rejected = true;
        let last = self.paid.iter().rev().find(|p| !p.rejected);
        self.payment.paid_at = last.map(|p| p.at);
        if self.payment.status == SUCCESS {
            let status = if self.created { PENDING } else { REJECTED };
            self.payment.status = status.into();
        }
    }

    fn view(&self, now: Millis) -> PaymentView {
        let id = || self.payment.reference_no.clone();
        let mut actions = Vec::new();
        if self.payment.status(now) == PENDING {
            actions.push(Command::Pay {
                reference_no: id(),
                amount: None,
                fault: None,
            });
            actions.push(Command::Expire { reference_no: id() });
        }
        if !self.paid.is_empty() {
            actions.push(Command::Notify {
                reference_no: id(),
                fault: None,
            });
        }
        let payments: Vec<Value> = self
            .paid
            .iter()
            .map(|p| {
                json!({
                    "payment_request_id": p.id,
                    "amount": p.amount.value(),
                    "app_flag": p.app_flag,
                    "warning": p.no_flag.then_some("the app sent no paymentFlagStatus"),
                    "rejected": p.rejected,
                })
            })
            .collect();
        let details = json!({
            "virtual_account_no": self.account_no(),
            "name": self.bill.name,
            "trx_type": (self.bill.kind != char::default()).then(|| self.bill.kind.to_string()),
            "paid_amount": self.total_paid().value(),
            "bill_details": self.bill.details,
            "free_texts": self.bill.texts,
            "payments": payments,
            "reason": self.reason,
        });
        let actions = actions.into_iter().map(crate::Command::Va).collect();
        let mut view = self.payment.view(Product::Va, now, actions, details);
        view.amount = self.bill.total;
        view
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct State {
    accounts: VecDeque<Account>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Command {
    /// The customer enters a number of which the app holds the bill.
    Inquire {
        partner_service_id: String,
        customer_no: String,
        /// What the customer keyed in, like `10000.00`.
        #[serde(default)]
        amount: Option<String>,
        #[serde(default)]
        fault: Option<Fault>,
    },
    /// `amount` is like `10000.00`; without it, what is asked.
    Pay {
        reference_no: String,
        #[serde(default)]
        amount: Option<String>,
        #[serde(default)]
        fault: Option<Fault>,
    },
    /// Ends the validity period now. No call is made.
    Expire { reference_no: String },
    /// Sends the latest payment call again. With a fault on a number that is
    /// not paid, the call claims it was.
    Notify {
        reference_no: String,
        #[serde(default)]
        fault: Option<Fault>,
    },
}

fn money(text: Option<String>) -> Result<Option<Money>, CommandError> {
    text.map(|text| {
        Money::parse(&text)
            .ok_or_else(|| CommandError::Invalid("the amount must be like 10000.00".into()))
    })
    .transpose()
}

impl State {
    pub(crate) const ROUTES: &'static [Route<State>] = &[
        Route {
            method: "POST",
            path: "/v1.0/transfer-va/status",
            service: "26",
            run: State::status,
        },
        Route {
            method: "POST",
            path: "/v1.0/transfer-va/create-va",
            service: "27",
            run: State::create,
        },
        Route {
            method: "PUT",
            path: "/v1.0/transfer-va/update-va",
            service: "28",
            run: State::update,
        },
        Route {
            method: "PUT",
            path: "/v1.0/transfer-va/update-status",
            service: "29",
            run: State::update_status,
        },
        Route {
            method: "POST",
            path: "/v1.0/transfer-va/inquiry-va",
            service: "30",
            run: State::inquiry,
        },
        Route {
            method: "DELETE",
            path: "/v1.0/transfer-va/delete-va",
            service: "31",
            run: State::delete,
        },
    ];

    /// The latest number the app created that is not deleted.
    fn find(&mut self, number: &Number, trx_id: Option<&str>) -> Result<&mut Account, Fail> {
        self.accounts
            .iter_mut()
            .rev()
            .find(|a| {
                a.created
                    && a.is(number.partner, number.customer)
                    && a.payment.status != CANCELED
                    && trx_id.is_none_or(|id| a.payment.partner_reference_no == id)
            })
            .ok_or(NO_ACCOUNT)
    }

    fn known(&self, trx_id: &str) -> Result<(), Fail> {
        let mut accounts = self.accounts.iter();
        accounts
            .any(|a| a.created && a.payment.partner_reference_no == trx_id)
            .then_some(())
            .ok_or(NOT_FOUND)
    }

    /// Whether a number the app created is waiting to be paid.
    fn in_use(&self, partner: &str, customer: &str, now: Millis) -> bool {
        self.accounts
            .iter()
            .any(|a| a.created && a.is(partner, customer) && a.payment.status(now) == PENDING)
    }

    fn create(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let partner = call.required("partnerServiceId", 8)?;
        let given = call.text("customerNo", 20)?;
        let account = call.text("virtualAccountNo", 28)?;
        let trx_id = call.required("trxId", 64)?;
        let customer = match given {
            Some(customer) if digits(customer, 20) => customer.to_string(),
            Some(_) => return Err(BAD_FORMAT),
            None => core.customer_no(),
        };
        let joined = format!("{}{customer}", partner.trim_start());
        if account.is_some_and(|a| a.trim_start() != joined) {
            return Err(BAD_FORMAT);
        }
        let bill = Bill::read(call, core.config.limits.max_amount)?;
        let now = core.now();
        let expires_at = match call.time("expiredDate")? {
            Some(at) if at <= now => return Err(BAD_FORMAT),
            Some(at) => at,
            None => now.saturating_add(core.open_ms(Product::Va, OPEN_MS)),
        };
        payment::unused(&self.accounts, trx_id, call)?;
        if self.in_use(partner, &customer, now) {
            return Err(Fail(409, 0));
        }
        let new = Account {
            payment: Payment {
                reference_no: core.reference(),
                partner_reference_no: trx_id.into(),
                external_id: call.external_id.clone(),
                request_hash: fingerprint(call),
                store_id: None,
                amount: Money::default(),
                status: PENDING.into(),
                created_at: now,
                expires_at: Some(expires_at),
                paid_at: None,
                refunds: Vec::new(),
            },
            partner: pad(partner),
            customer: customer.clone(),
            created: true,
            bill,
            paid: Vec::new(),
            had_payment: false,
            reason: None,
        };
        let account = account.map_or_else(|| new.account_no(), str::to_string);
        let data = new.data(&Number {
            partner,
            customer: &customer,
            account: &account,
        });
        let max = core.config.limits.max_payments;
        push_bounded(&mut self.accounts, new, max);
        answer(data)
    }

    fn update(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let number = Number::read(call)?;
        let trx_id = call.required("trxId", 64)?;
        let bill = Bill::read(call, core.config.limits.max_amount)?;
        let now = core.now();
        let expires_at = call.time("expiredDate")?;
        if expires_at.is_some_and(|at| at <= now) {
            return Err(BAD_FORMAT);
        }
        let account = self.find(&number, Some(trx_id))?;
        open(account.payment.status(now))?;
        if bill.kind == 'I' && bill.total <= Some(account.total_paid()) {
            return Err(BAD_AMOUNT);
        }
        account.bill = bill;
        account.payment.expires_at = expires_at.or(account.payment.expires_at);
        let mut data = account.data(&number);
        data.remove("freeTexts");
        data.insert("lastUpdateDate".into(), time::format(now).into());
        answer(data)
    }

    fn update_status(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let number = Number::read(call)?;
        let trx_id = call.required("trxId", 64)?;
        let paid = match call.required("paidStatus", 1)? {
            "Y" => true,
            "N" => false,
            _ => return Err(BAD_FORMAT),
        };
        let now = core.now();
        let account = self.find(&number, Some(trx_id))?;
        let status = account.payment.status(now);
        // `N` takes back a paid number (A41).
        if paid || status != SUCCESS {
            open(status)?;
        }
        if paid {
            account.payment.status = SUCCESS.into();
            account.payment.paid_at = Some(now);
        } else {
            account.payment.status = PENDING.into();
            account.payment.paid_at = None;
            account.paid.clear();
        }
        let mut data = account.data(&number);
        data.remove("billDetails");
        data.remove("freeTexts");
        data.insert("lastUpdateDate".into(), time::format(now).into());
        answer(data)
    }

    fn inquiry(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let number = Number::read(call)?;
        let trx_id = call.required("trxId", 64)?;
        self.known(trx_id)?;
        let account = self.find(&number, Some(trx_id))?;
        if account.payment.status(core.now()) == EXPIRED {
            return Err(Fail(404, 19));
        }
        answer(account.data(&number))
    }

    fn delete(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let number = Number::read(call)?;
        let trx_id = call.text("trxId", 64)?;
        if let Some(id) = trx_id {
            self.known(id)?;
        }
        let account = self.find(&number, trx_id)?;
        if account.payment.status(core.now()) == SUCCESS {
            return Err(Fail(404, 14));
        }
        account.payment.status = CANCELED.into();
        let mut data = Map::new();
        number.write(&mut data);
        data.insert("trxId".into(), json!(account.payment.partner_reference_no));
        answer(data)
    }

    fn status(&mut self, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        let number = Number::read(call)?;
        let inquiry_id = call.text("inquiryRequestId", 128)?;
        let payment_id = call.text("paymentRequestId", 128)?;
        let wanted = payment_id.or(inquiry_id);
        // A31: without an ID, the latest.
        let account = self
            .accounts
            .iter()
            .rev()
            .find(|a| {
                a.is(number.partner, number.customer)
                    && a.payment.status != CANCELED
                    && wanted.is_none_or(|id| {
                        a.payment.reference_no == id || a.paid.iter().any(|p| p.id == id)
                    })
            })
            .ok_or(NOT_FOUND)?;
        let paid = account
            .paid
            .iter()
            .rev()
            .find(|p| Some(p.id.as_str()) == wanted);
        let paid = paid.or_else(|| account.paid.last());
        let flag = match (paid, account.payment.status(core.now())) {
            (Some(paid), _) if paid.rejected => "01",
            (Some(_), _) | (None, SUCCESS) => SUCCESS,
            (None, EXPIRED) => "02",
            _ => PENDING,
        };
        let mut data = Map::new();
        account.bill.write(&mut data);
        data.retain(|name, _| ["totalAmount", "billDetails", "freeTexts"].contains(&name.as_str()));
        number.write(&mut data);
        let inquiry_id = inquiry_id.unwrap_or(&account.payment.reference_no);
        data.insert("inquiryRequestId".into(), inquiry_id.into());
        data.insert("paymentFlagStatus".into(), flag.into());
        data.insert("paidAmount".into(), account.total_paid().json());
        if let Some(paid) = paid {
            data.insert("paymentRequestId".into(), json!(paid.id));
        }
        if let Some(at) = account.payment.paid_at {
            data.insert("trxDateTime".into(), time::format(at).into());
            data.insert("transactionDate".into(), time::format(at).into());
        }
        answer(data)
    }

    fn inquire(
        &mut self,
        core: &mut Core,
        partner: &str,
        customer: &str,
        keyed: Option<Money>,
        fault: Option<Fault>,
    ) -> Result<String, CommandError> {
        if !digits(partner.trim_start(), 8) || !digits(customer, 20) {
            let why = "a number is up to 8 digits, then up to 20 digits";
            return Err(CommandError::Invalid(why.into()));
        }
        let now = core.now();
        if self.in_use(partner, customer, now) {
            let why = "the app created this number: pay it";
            return Err(CommandError::NotAllowed(why.into()));
        }
        let id = core.reference();
        let new = Account {
            payment: Payment {
                reference_no: id.clone(),
                partner_reference_no: id.clone(),
                external_id: String::new(),
                request_hash: String::new(),
                store_id: None,
                amount: Money::default(),
                status: INITIATED.into(),
                created_at: now,
                expires_at: None,
                paid_at: None,
                refunds: Vec::new(),
            },
            partner: pad(partner),
            customer: customer.into(),
            created: false,
            bill: Bill::default(),
            paid: Vec::new(),
            had_payment: false,
            reason: None,
        };
        core.notify(new.inquiry_notice(keyed), fault)?;
        let max = core.config.limits.max_payments;
        push_bounded(&mut self.accounts, new, max);
        Ok(id)
    }

    pub(crate) fn command(
        &mut self,
        core: &mut Core,
        command: Command,
    ) -> Result<Outcome, CommandError> {
        let reference = match &command {
            Command::Inquire {
                partner_service_id,
                customer_no,
                amount,
                fault,
            } => {
                let keyed = money(amount.clone())?;
                let id = self.inquire(core, partner_service_id, customer_no, keyed, *fault)?;
                return Ok(Outcome {
                    reference_no: Some(id),
                    data: Value::Null,
                });
            }
            Command::Pay { reference_no, .. }
            | Command::Expire { reference_no }
            | Command::Notify { reference_no, .. } => reference_no.clone(),
        };
        let stored = self
            .accounts
            .iter_mut()
            .find(|a| a.payment.reference_no == reference)
            .ok_or(CommandError::NotFound)?;
        // Work on a copy, so that a refused fault changes nothing.
        let mut account = stored.clone();
        match command {
            Command::Inquire { .. } => {}
            Command::Pay { amount, fault, .. } => {
                let max = core.config.limits.max_amount;
                let amount = account.amount(money(amount)?, max)?;
                account.pay(core, amount)?;
                if let Some(paid) = account.paid.last() {
                    core.notify(account.payment_notice(paid), fault)?;
                }
            }
            Command::Expire { .. } => account.payment.expire(core.now())?,
            Command::Notify { fault, .. } => {
                let claimed = match account.paid.last() {
                    Some(paid) => paid.clone(),
                    None if fault.is_some() && account.payment.status(core.now()) == PENDING => {
                        Paid {
                            id: reference.clone(),
                            amount: account.amount(None, core.config.limits.max_amount)?,
                            at: core.now(),
                            app_flag: None,
                            no_flag: false,
                            rejected: false,
                        }
                    }
                    None => {
                        let why = "there is no payment to tell the app about";
                        return Err(CommandError::NotAllowed(why.into()));
                    }
                };
                core.notify(account.payment_notice(&claimed), fault)?;
            }
        }
        *stored = account;
        Ok(Outcome {
            reference_no: Some(reference),
            data: Value::Null,
        })
    }

    pub(crate) fn payments(&self, now: Millis) -> Vec<PaymentView> {
        self.accounts.iter().map(|a| a.view(now)).collect()
    }

    pub(crate) fn delivered(&mut self, core: &mut Core, sent: &Sent) {
        let inquiry = sent.path == INQUIRY_PATH;
        let account = self.accounts.iter_mut().find(|a| {
            if inquiry {
                a.payment.reference_no == sent.reference
            } else {
                a.paid.iter().any(|p| p.id == sent.reference)
            }
        });
        match account {
            Some(account) if inquiry => account.take_bill(core, sent),
            Some(account) => account.take_flag(sent),
            None => {}
        }
    }
}
