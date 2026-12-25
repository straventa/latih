//! What a screen shows, and the two logs. Nothing here holds a key, the client
//! secret or an access token.

use crate::core::{Core, TOKEN_PREFIX};
use crate::{time, Command, Delivery, DeliveryId, Fault, Millis, NextReply, Product, Signing};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bytes of a body or answer kept in a log, counted as they are in JSON.
const LOG_BYTES: usize = 2048;
const LOG_HEADERS: usize = 32;
/// Bytes of all header names and values of one entry.
const LOG_HEADER_BYTES: usize = 8192;
/// A callback's `curl` text, counted as it is in JSON. A longer one is left
/// out, as a cut command cannot be run.
const LOG_CURL_BYTES: usize = 8192;
/// Bytes of a method or header name.
const LOG_NAME_BYTES: usize = 64;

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
    /// `None` when any amount may be paid, or none is known yet.
    pub amount: Option<Money>,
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
    /// There is no callback address, or too many callbacks were waiting.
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
    /// A `curl` command that sends this callback, with its test signature and
    /// without the access token. There is one if the callback was sent, or had
    /// no address to go to.
    pub curl: Option<String>,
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
    /// How calls to the app are signed now.
    pub callback_signing: Signing,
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

    /// Scrubbed and cut to the log size.
    pub(crate) fn log_text(&self, bytes: &[u8]) -> String {
        self.log_cut(bytes, LOG_BYTES, None)
    }

    /// A method or header name.
    pub(crate) fn log_name(&self, bytes: &[u8]) -> String {
        self.log_cut(bytes, LOG_NAME_BYTES, None)
    }

    /// An answer to a call that carried `token`.
    pub(crate) fn log_answer(&self, bytes: &[u8], token: Option<&str>) -> String {
        self.log_cut(bytes, LOG_BYTES, token)
    }

    /// At most `max` bytes of JSON. Only the start of the input is read, so that
    /// the work does not grow with it.
    fn log_cut(&self, bytes: &[u8], max: usize, token: Option<&str>) -> String {
        // The longest text `scrub` looks for. That much more is read, and as
        // much is left off the end, where a secret may have been split.
        let secrets = [Some(self.config.client_secret.as_str()), token];
        let longest = secrets
            .into_iter()
            .chain([
                self.queue.app_token(),
                Some("-----BEGIN"),
                Some(TOKEN_PREFIX),
            ])
            .flatten()
            .map(str::len)
            .max()
            .unwrap_or_default();
        let window = max.saturating_add(longest);
        let start = &bytes[..bytes.len().min(window)];
        let mut text = String::from_utf8_lossy(start).into_owned();
        if let Some(token) = token.filter(|t| !t.is_empty()) {
            text = text.replace(token, "[hidden]");
        }
        let mut text = self.scrub(&text);
        let mut size = 0;
        let too_long = text.char_indices().find(|&(_, c)| {
            size += match c {
                '"' | '\\' => 2,
                c if c < ' ' => 6,
                c => c.len_utf8(),
            };
            size > max
        });
        let mut end = too_long.map_or(text.len(), |(at, _)| at);
        if bytes.len() > window {
            end = end.min(text.len().saturating_sub(longest));
        }
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text
    }

    /// The `curl` text of a callback for the log.
    pub(crate) fn log_curl(&self, delivery: &Delivery) -> Option<String> {
        let mut shown = delivery.clone();
        // Hidden before quoting, which could split a secret.
        shown.url = self.scrub(&shown.url);
        shown.body = self
            .scrub(&String::from_utf8_lossy(&shown.body))
            .into_bytes();
        for (name, value) in &mut shown.headers.0 {
            if name == "Authorization" {
                *value = "Bearer [hidden]".into();
            }
        }
        let curl = shown.curl();
        serde_json::to_string(&curl)
            .is_ok_and(|json| json.len() <= LOG_CURL_BYTES)
            .then_some(curl)
    }

    pub(crate) fn log_headers(&self, headers: &crate::Headers) -> Vec<(String, String)> {
        let mut left = LOG_HEADER_BYTES;
        headers
            .redacted()
            .iter()
            .take(LOG_HEADERS)
            .map_while(|(n, v)| {
                if left == 0 {
                    return None;
                }
                let name = self.log_cut(n.as_bytes(), LOG_NAME_BYTES.min(left), None);
                left -= name.len();
                let value = self.log_cut(v.as_bytes(), LOG_BYTES.min(left), None);
                left -= value.len();
                Some((name, value))
            })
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
        callback_signing: core.config.callback_signing,
        now: time::format(now),
        offset_seconds: core.offset / 1000,
        next_reply: core.next_reply,
        payments,
        requests: core.requests.iter().cloned().collect(),
        callbacks: core.callbacks.iter().cloned().collect(),
        waiting_callbacks: core.queue.len(),
    }
}
