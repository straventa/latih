//! What the products with payments share: the record, the duplicate rule (A13),
//! the lookup by original ID (A35), expiry (A6), cancel (A28) and refunds
//! (A29).

use crate::core::Core;
use crate::snap::{Call, Fail, BAD_FORMAT, MISSING};
use crate::view::{Money, PaymentView};
use crate::{products::status_text, time, Command, CommandError, Millis, Product};
use latih_core::body_hash;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;

pub(crate) const SUCCESS: &str = "00";
pub(crate) const PENDING: &str = "03";
pub(crate) const REFUNDED: &str = "04";
pub(crate) const CANCELED: &str = "05";
pub(crate) const FAILED: &str = "06";
pub(crate) const EXPIRED: &str = "08";

const NOT_FOUND: Fail = Fail(404, 1);

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Refund {
    pub refund_no: String,
    pub partner_refund_no: String,
    pub amount: Money,
    pub at: Millis,
    /// `None` for a refund made from the screen.
    request_hash: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Payment {
    pub reference_no: String,
    pub partner_reference_no: String,
    pub external_id: String,
    /// The request is not kept: it can be large.
    pub request_hash: String,
    pub store_id: Option<String>,
    pub amount: Money,
    /// As stored; a pending payment is expired once `expires_at` is reached.
    pub status: String,
    pub created_at: Millis,
    pub expires_at: Option<Millis>,
    pub paid_at: Option<Millis>,
    pub refunds: Vec<Refund>,
}

/// A product's record that holds a `Payment`.
pub(crate) trait Record {
    fn payment(&self) -> &Payment;
    fn payment_mut(&mut self) -> &mut Payment;
}

impl Record for Payment {
    fn payment(&self) -> &Payment {
        self
    }

    fn payment_mut(&mut self) -> &mut Payment {
        self
    }
}

/// What tells two requests apart.
pub(crate) fn fingerprint(call: &Call) -> String {
    // Text written from parsed JSON always hashes.
    body_hash(call.body.to_string().as_bytes()).unwrap_or_default()
}

/// The answer to a reference that was used before.
fn repeated(earlier: Option<&str>, call: &Call) -> Fail {
    if earlier == Some(fingerprint(call).as_str()) {
        Fail(409, 1)
    } else {
        Fail(404, 18)
    }
}

/// Refuses a `partnerReferenceNo` that is already used.
pub(crate) fn unused<T: Record>(
    records: &VecDeque<T>,
    partner: &str,
    call: &Call,
) -> Result<(), Fail> {
    let mut payments = records.iter().map(Record::payment);
    match payments.find(|p| p.partner_reference_no == partner) {
        Some(first) => Err(repeated(Some(&first.request_hash), call)),
        None => Ok(()),
    }
}

/// The record named by the first `original` ID given.
pub(crate) fn original<'a, T: Record>(
    records: &'a mut VecDeque<T>,
    call: &Call,
) -> Result<&'a mut T, Fail> {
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
    records
        .iter_mut()
        .rev()
        .find(|r| found(r.payment()) == id)
        .ok_or(NOT_FOUND)
}

/// A refund asked for by the app.
pub(crate) fn refund<'a, T: Record>(
    records: &'a mut VecDeque<T>,
    core: &mut Core,
    call: &Call,
) -> Result<(&'a mut T, Refund), Fail> {
    call.required("originalPartnerReferenceNo", 64)?;
    let number = call.required("partnerRefundNo", 64)?;
    let amount = call.money("refundAmount")?;
    call.text("reason", 256)?;
    let earlier = records
        .iter()
        .flat_map(|r| &r.payment().refunds)
        .find(|r| r.partner_refund_no == number);
    if let Some(earlier) = earlier {
        return Err(repeated(earlier.request_hash.as_deref(), call));
    }
    let record = original(records, call)?;
    let hash = Some(fingerprint(call));
    let refund = record
        .payment_mut()
        .add_refund(core, number.into(), amount, hash)?;
    Ok((record, refund))
}

pub(crate) fn not_pending() -> CommandError {
    CommandError::NotAllowed("the payment is no longer pending".into())
}

impl Payment {
    pub fn status(&self, now: Millis) -> &str {
        if self.status == PENDING && self.expires_at.is_some_and(|at| now >= at) {
            EXPIRED
        } else {
            &self.status
        }
    }

    pub fn refunded(&self) -> Money {
        Money(self.refunds.iter().map(|r| r.amount.0).sum())
    }

    fn left(&self) -> Money {
        Money(self.amount.0.saturating_sub(self.refunded().0))
    }

    /// Ends a pending payment as `status`.
    pub fn finish(&mut self, now: Millis, status: &str) -> Result<(), CommandError> {
        if self.status(now) != PENDING {
            return Err(not_pending());
        }
        self.status = status.into();
        if status == SUCCESS {
            self.paid_at = Some(now);
        }
        Ok(())
    }

    /// Ends the validity period now.
    pub fn expire(&mut self, now: Millis) -> Result<(), CommandError> {
        if self.status(now) != PENDING {
            return Err(not_pending());
        }
        self.expires_at = Some(now);
        Ok(())
    }

    /// Cancels a payment that is not final. An `amount` must be the whole one.
    pub fn cancel(&mut self, now: Millis, amount: Option<Money>) -> Result<(), Fail> {
        if self.status(now) != PENDING {
            return Err(Fail(405, 1));
        }
        // Services 57 and 77 have no "invalid amount" code.
        if amount.is_some_and(|a| a != self.amount) {
            return Err(BAD_FORMAT);
        }
        self.status = CANCELED.into();
        Ok(())
    }

    /// Records a refund of `amount`, or of all that is left.
    pub fn add_refund(
        &mut self,
        core: &mut Core,
        partner_refund_no: String,
        amount: Option<Money>,
        request_hash: Option<String>,
    ) -> Result<Refund, Fail> {
        if self.status != SUCCESS {
            return Err(Fail(404, 0));
        }
        let left = self.left();
        let amount = amount.unwrap_or(left);
        if amount > left || amount.0 == 0 {
            return Err(Fail(404, 13));
        }
        if self.refunds.len() >= core.config.limits.max_refunds {
            return Err(Fail(403, 15));
        }
        let refund = Refund {
            refund_no: core.reference(),
            partner_refund_no,
            amount,
            at: core.now(),
            request_hash,
        };
        self.refunds.push(refund.clone());
        if self.left().0 == 0 {
            self.status = REFUNDED.into();
        }
        Ok(refund)
    }

    /// A refund made from the screen, of `amount` or of all that is left.
    pub fn refund_by_command(
        &mut self,
        core: &mut Core,
        amount: Option<String>,
    ) -> Result<(), CommandError> {
        let invalid = || CommandError::Invalid("the amount must be like 10000.00".into());
        let amount = amount
            .map(|a| Money::parse(&a).ok_or_else(invalid))
            .transpose()?;
        let number = core.reference();
        self.add_refund(core, number, amount, None).map_err(|_| {
            let why = "only a paid payment can be refunded, up to what is left";
            CommandError::NotAllowed(why.into())
        })?;
        Ok(())
    }

    pub fn view(
        &self,
        product: Product,
        now: Millis,
        actions: Vec<Command>,
        details: Value,
    ) -> PaymentView {
        let status = self.status(now);
        PaymentView {
            product,
            reference_no: self.reference_no.clone(),
            partner_reference_no: self.partner_reference_no.clone(),
            status: status.into(),
            status_text: status_text(status).into(),
            amount: Some(self.amount),
            refunded: self.refunded(),
            created_at: time::format(self.created_at),
            paid_at: self.paid_at.map(time::format),
            expires_at: self.expires_at.map(time::format),
            actions,
            details,
        }
    }
}
