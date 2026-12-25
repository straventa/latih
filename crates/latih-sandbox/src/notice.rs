//! The bodies of the payment callbacks and the changes a fault makes to them,
//! shared with `latih check` so that it sends what `latih up` sends.

use crate::products::status_text;
use crate::{CommandError, Money, Product};
use serde_json::{json, Value};

/// The SNAP path the callback of a payment goes to.
pub fn path(product: Product) -> &'static str {
    match product {
        Product::Qris => "/v1.0/qr/qr-mpm-notify",
        Product::Va => "/v1.0/transfer-va/payment",
        Product::Debit => "/v1.0/debit/notify",
        Product::Transfer => "/v1.0/transfer/notify",
    }
}

/// What every payment callback tells.
pub struct Paid<'a> {
    pub reference_no: &'a str,
    pub partner_reference_no: &'a str,
    pub amount: Money,
}

/// The QRIS notification (52).
pub fn qris(paid: &Paid, status: &str, store_id: Option<&str>) -> Value {
    let mut body = json!({
        "originalReferenceNo": paid.reference_no,
        "originalPartnerReferenceNo": paid.partner_reference_no,
        "latestTransactionStatus": status,
        "transactionStatusDesc": status_text(status),
        "amount": paid.amount.json(),
        "additionalInfo": {},
    });
    if let Some(store) = store_id {
        body["externalStoreId"] = store.into();
    }
    body
}

/// The e-wallet and direct debit notification (56). The times are ISO 8601.
pub fn debit(
    paid: &Paid,
    status: &str,
    external_id: &str,
    created: &str,
    finished: Option<&str>,
    store_id: Option<&str>,
) -> Value {
    let mut body = qris(paid, status, store_id);
    body["originalExternalId"] = external_id.into();
    body["createdTime"] = created.into();
    if let Some(at) = finished {
        body["finishedTime"] = at.into();
    }
    body
}

/// The transfer notification (A18). The outcome is in `additionalInfo`, also
/// for a failure.
pub fn transfer(
    paid: &Paid,
    status: &str,
    source: &str,
    beneficiary: &str,
    bank_code: Option<&str>,
) -> Value {
    let mut body = json!({
        "originalReferenceNo": paid.reference_no,
        "originalPartnerReferenceNo": paid.partner_reference_no,
        "responseCode": "2000000",
        "responseMessage": "Successful",
        "amount": paid.amount.json(),
        "beneficiaryAccountNo": beneficiary,
        "sourceAccountNo": source,
        "additionalInfo": {
            "latestTransactionStatus": status,
            "transactionStatusDesc": status_text(status),
        },
    });
    if let Some(code) = bank_code {
        body["beneficiaryBankCode"] = code.into();
    }
    body
}

/// Adds one rupiah to the amount.
pub fn change_amount(product: Product, body: &mut Value) -> Result<(), CommandError> {
    // A virtual account payment has `paidAmount`; its bill inquiry has `amount`
    // when the customer keyed one in.
    let at = match product {
        Product::Va if body.get("paidAmount").is_some() => "/paidAmount/value",
        _ => "/amount/value",
    };
    let amount = body
        .pointer(at)
        .and_then(Value::as_str)
        .and_then(Money::parse);
    match (body.pointer_mut(at), amount) {
        (Some(value), Some(amount)) => {
            *value = Money(amount.0.saturating_add(100)).value().into();
            Ok(())
        }
        _ => Err(CommandError::NotAllowed(
            "this callback has no amount to change".into(),
        )),
    }
}

/// Changes the status, where the callback has one.
pub fn change_status(product: Product, body: &mut Value, status: &str) -> Result<(), CommandError> {
    let parent = match product {
        Product::Qris | Product::Debit => Some(""),
        Product::Transfer => Some("/additionalInfo"),
        Product::Va => None,
    };
    let fields = parent.and_then(|at| body.pointer_mut(at));
    match fields {
        Some(fields) if fields.get("latestTransactionStatus").is_some() => {
            fields["latestTransactionStatus"] = status.into();
            fields["transactionStatusDesc"] = status_text(status).into();
            Ok(())
        }
        _ => Err(CommandError::NotAllowed(
            "this callback has no status to change".into(),
        )),
    }
}
