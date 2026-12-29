//! What an app answers to a callback or a token request.

use crate::{timestamp, VerifyError};
use serde_json::{Map, Value};
use std::fmt;
use std::time::SystemTime;

/// Why a request is refused: by a verifier, or by your own checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// No `X-SIGNATURE`, or an empty one.
    MissingSignature,
    /// No `X-TIMESTAMP`, or an empty one.
    MissingTimestamp,
    /// HMAC only: no `Authorization: Bearer` token.
    MissingToken,
    /// Token requests only: the client ID is not the expected one.
    WrongClientId,
    /// The timestamp is not ISO 8601 with an offset.
    MalformedTimestamp,
    /// Token requests only: the timestamp is more than 5 minutes from now.
    StaleTimestamp,
    /// The body ends inside a JSON string, or is not the JSON you expect.
    MalformedBody,
    /// The signature does not match.
    BadSignature,
    /// A signed header came more than once. See [`single_header`].
    RepeatedHeader,
    /// Yours: the token of a verified HMAC callback is not one you issued.
    InvalidToken,
    /// Yours: no such order. Services 24 and 25 answer case 12, about the bill.
    NotFound,
    /// Yours: the amount or currency is not the order's.
    InvalidAmount,
    /// Yours: something failed on your side.
    Internal,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Reason::MissingSignature => "the signature is missing or empty",
            Reason::MissingTimestamp => "the timestamp is missing or empty",
            Reason::MissingToken => "the bearer access token is missing",
            Reason::WrongClientId => "the client ID is not the expected one",
            Reason::MalformedTimestamp => "the timestamp is not ISO 8601 with an offset",
            Reason::StaleTimestamp => "the timestamp is more than 5 minutes from now",
            Reason::MalformedBody => "the body is not the JSON expected",
            Reason::BadSignature => "the signature does not match",
            Reason::RepeatedHeader => "a signed header came more than once",
            Reason::InvalidToken => "the access token is not a known one",
            Reason::NotFound => "no such order",
            Reason::InvalidAmount => "the amount or currency is not the order's",
            Reason::Internal => "something failed",
        })
    }
}

impl std::error::Error for Reason {}

impl From<VerifyError> for Reason {
    fn from(error: VerifyError) -> Self {
        match error {
            VerifyError::MissingSignature => Reason::MissingSignature,
            VerifyError::MissingTimestamp => Reason::MissingTimestamp,
            VerifyError::MissingToken => Reason::MissingToken,
            VerifyError::WrongClientId => Reason::WrongClientId,
            VerifyError::MalformedTimestamp => Reason::MalformedTimestamp,
            VerifyError::StaleTimestamp => Reason::StaleTimestamp,
            VerifyError::MalformedBody => Reason::MalformedBody,
            VerifyError::BadSignature => Reason::BadSignature,
            _ => Reason::Internal,
        }
    }
}

/// The one value of a header, or `None`. Refuses a header that came twice, which
/// [`Callback`](crate::Callback) cannot see. Names are compared without regard
/// to case. A value that is not UTF-8 is given as `"\u{fffd}"`, which every
/// check refuses.
pub fn single_header<'a>(
    headers: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    name: &str,
) -> Result<Option<&'a str>, Reason> {
    let mut values = headers
        .into_iter()
        .filter(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, value)| std::str::from_utf8(value).unwrap_or("\u{fffd}"));
    let value = values.next();
    match values.next() {
        Some(_) => Err(Reason::RepeatedHeader),
        None => Ok(value),
    }
}

/// An answer to send. `Debug` hides the body.
#[derive(Clone)]
#[non_exhaustive]
pub struct Reply {
    /// The HTTP status.
    pub status: u16,
    /// Content-Type and X-TIMESTAMP.
    pub headers: [(&'static str, String); 2],
    /// JSON.
    pub body: String,
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reply")
            .field("status", &self.status)
            .field("body_bytes", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// Success: `"52"` gives 2005200. `service` is the two digits of the callback:
/// 52 QRIS, 25 virtual account payment, 24 virtual account inquiry, 56
/// e-wallet. Also the answer to a repeat of a payment you already credited.
///
/// # Panics
///
/// If `service` is not two digits.
pub fn ack(service: &str) -> Reply {
    ack_with(service, Map::new())
}

/// [`ack`] with more members, such as `virtualAccountData` for 24 and 25. They
/// cannot replace `responseCode` or `responseMessage`.
///
/// # Panics
///
/// As [`ack`] does.
pub fn ack_with(service: &str, fields: Map<String, Value>) -> Reply {
    answer(service, 200, 0, "Successful", fields)
}

/// The answer that refuses a request.
///
/// # Panics
///
/// As [`ack`] does.
pub fn reject(service: &str, reason: impl Into<Reason>) -> Reply {
    let (status, case, message) = match reason.into() {
        Reason::MissingSignature | Reason::MissingTimestamp => (400, 2, "Invalid mandatory field"),
        Reason::MalformedTimestamp | Reason::RepeatedHeader => (400, 1, "Invalid field format"),
        Reason::MalformedBody => (400, 0, "Bad request"),
        Reason::BadSignature | Reason::WrongClientId | Reason::StaleTimestamp => {
            (401, 0, "Unauthorized")
        }
        Reason::MissingToken | Reason::InvalidToken => (401, 1, "Invalid token"),
        // Virtual account services name the bill instead.
        Reason::NotFound if matches!(service, "24" | "25") => {
            (404, 12, "Invalid bill or virtual account")
        }
        Reason::NotFound => (404, 1, "Transaction not found"),
        Reason::InvalidAmount => (404, 13, "Invalid amount"),
        Reason::Internal => (500, 0, "General error"),
    };
    answer(service, status, case, message, Map::new())
}

fn answer(
    service: &str,
    status: u16,
    case: u8,
    message: &str,
    mut body: Map<String, Value>,
) -> Reply {
    assert!(
        service.len() == 2 && service.bytes().all(|b| b.is_ascii_digit()),
        "a service code is two digits"
    );
    let code = format!("{status}{service}{case:02}");
    body.insert("responseCode".into(), code.into());
    body.insert("responseMessage".into(), message.into());
    Reply {
        status,
        headers: [
            ("Content-Type", "application/json".into()),
            ("X-TIMESTAMP", timestamp(SystemTime::now())),
        ],
        body: Value::Object(body).to_string(),
    }
}
