//! The request and response types. No HTTP library: the program around the
//! sandbox converts to and from these.

use std::fmt;

/// The headers whose values are shown. Any other may hold a credential of the
/// developer's own systems.
const SHOWN: [&str; 8] = [
    "Content-Type",
    "X-TIMESTAMP",
    "X-SIGNATURE",
    "X-CLIENT-KEY",
    "X-PARTNER-ID",
    "X-EXTERNAL-ID",
    "CHANNEL-ID",
    "ORIGIN",
];

/// Headers in order. Names are matched without regard to case.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Headers(pub Vec<(String, String)>);

impl Headers {
    /// The first value of `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Every value of `name`, in order.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .filter(move |(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn push(&mut self, name: &str, value: impl Into<String>) {
        self.0.push((name.into(), value.into()));
    }

    /// The headers with every value hidden but those in `SHOWN`.
    pub(crate) fn redacted(&self) -> Vec<(String, String)> {
        let shown = |name: &str| SHOWN.iter().any(|s| s.eq_ignore_ascii_case(name));
        self.0
            .iter()
            .map(|(n, v)| {
                let value = if shown(n) { v } else { "[hidden]" };
                (n.clone(), value.to_string())
            })
            .collect()
    }
}

impl fmt::Debug for Headers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.redacted()).finish()
    }
}

/// A request from the app. `Debug` shows no query, header value or body, as
/// any of them may hold a secret.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// Relative URL with its query, without any prefix of the server's own.
    pub path: String,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("path", &self.path.split('?').next().unwrap_or_default())
            .field(
                "headers",
                &self.headers.0.iter().map(|(n, _)| n).collect::<Vec<_>>(),
            )
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

/// The reply to the app. `Debug` hides the body, which may hold a token.
#[derive(Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Headers,
    pub body: Vec<u8>,
    /// How long the server should wait before it sends this.
    pub delay_ms: u64,
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .field("body_bytes", &self.body.len())
            .field("delay_ms", &self.delay_ms)
            .finish()
    }
}
