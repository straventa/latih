//! What a screen shows, and the two logs. Nothing here holds a key, the client
//! secret or an access token.

use crate::core::{Core, TOKEN_PREFIX};
use crate::{time, Command, DeliveryId, Fault, Millis, NextReply, Product};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bytes of a body or answer kept in a log.
const LOG_BYTES: usize = 2048;
const LOG_HEADERS: usize = 32;

/// An amount in rupiah, held in hundredths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Money(pub u64);

impl Money {
    /// Up to 16 digits, a point, then 2 digits.
    pub(crate) fn parse(value: &str) -> Option<Money> {
        let (whole, part) = value.split_once('.')?;
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty() || whole.len() > 16 || part.len() != 2 {
            return None;
        }
        if !digits(whole) || !digits(part) {
            return None;
        }
        format!("{whole}{part}").parse().ok().map(Money)
    }

    pub fn value(self) -> String {
        format!("{}.{:02}", self.0 / 100, self.0 % 100)
    }

    /// The SNAP money object.
    pub(crate) fn json(self) -> Value {
        serde_json::json!({ "value": self.value(), "currency": "IDR" })
    }
}

/// One payment of any product.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaymentView {
    pub product: Product,
    pub reference_no: String,
    pub partner_reference_no: String,
    /// SNAP `latestTransactionStatus`.
    pub status: String,
    pub status_text: String,
    pub amount: Money,
    pub refunded: Money,
    pub created_at: String,
    pub paid_at: Option<String>,
    pub expires_at: Option<String>,
    /// Commands that can be run on this payment now, ready to post.
    pub actions: Vec<Command>,
    /// What only this product has, such as a virtual account number.
    pub details: Value,
}

/// A request from the app and the reply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequestEntry {
    pub at: String,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub status: u16,
    pub reply: String,
    /// Why a signature was refused, in plain English.
    pub mistake: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallbackOutcome {
    /// Sent, with no answer yet.
    Waiting,
    Succeeded,
    Failed,
    /// Never sent, on purpose.
    Dropped,
    /// There is no callback address.
    NotSent,
}

/// One attempt to call the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallbackEntry {
    pub id: DeliveryId,
    /// `None` for the access token request.
    pub product: Option<Product>,
    pub reference_no: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub fault: Option<Fault>,
    pub attempt: u32,
    pub at: String,
    pub outcome: CallbackOutcome,
    pub status: Option<u16>,
    /// The app's answer, or why there is none.
    pub answer: String,
    pub next_retry_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    /// The simulated time, in Asia/Jakarta.
    pub now: String,
    pub offset_seconds: u64,
    pub next_reply: Option<NextReply>,
    pub payments: Vec<PaymentView>,
    pub requests: Vec<RequestEntry>,
    pub callbacks: Vec<CallbackEntry>,
    pub waiting_callbacks: usize,
}

impl Core {
    /// Hides the client secret, access tokens and PEM keys.
    pub(crate) fn scrub(&self, text: &str) -> String {
        let mut text = text.replace(&self.config.client_secret, "[hidden]");
        if let Some(token) = self.queue.app_token() {
            text = text.replace(token, "[hidden]");
        }
        if let Some(at) = text.find("-----BEGIN") {
            text.truncate(at);
            text.push_str("[hidden]");
        }
        let mut pieces = text.split(TOKEN_PREFIX);
        let mut out = pieces.next().unwrap_or_default().to_string();
        for piece in pieces {
            out.push_str("[hidden]");
            out.push_str(piece.trim_start_matches(|c: char| c.is_ascii_alphanumeric()));
        }
        out
    }

    /// Scrubbed, then cut to the log size.
    pub(crate) fn log_text(&self, bytes: &[u8]) -> String {
        let mut text = self.scrub(&String::from_utf8_lossy(bytes));
        let mut end = text.len().min(LOG_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text
    }

    pub(crate) fn log_headers(&self, headers: &crate::Headers) -> Vec<(String, String)> {
        headers
            .redacted()
            .iter()
            .take(LOG_HEADERS)
            .map(|(n, v)| (self.log_text(n.as_bytes()), self.log_text(v.as_bytes())))
            .collect()
    }

    fn scrub_json(&self, value: &mut Value) {
        match value {
            Value::String(s) => *s = self.scrub(s),
            Value::Array(items) => items.iter_mut().for_each(|v| self.scrub_json(v)),
            Value::Object(map) => map.values_mut().for_each(|v| self.scrub_json(v)),
            _ => {}
        }
    }
}

pub(crate) fn build(core: &Core, mut payments: Vec<PaymentView>, now: Millis) -> View {
    for payment in &mut payments {
        payment.partner_reference_no = core.scrub(&payment.partner_reference_no);
        core.scrub_json(&mut payment.details);
    }
    View {
        now: time::format(now),
        offset_seconds: core.offset / 1000,
        next_reply: core.next_reply,
        payments,
        requests: core.requests.iter().cloned().collect(),
        callbacks: core.callbacks.iter().cloned().collect(),
        waiting_callbacks: core.queue.len(),
    }
}
