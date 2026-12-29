//! SNAP BI signatures: build the string to sign, sign it, verify it, and
//! explain a wrong one. No file or network access, so it also runs in a browser.
//!
//! Source: SNAP security standard v1.0.2, sections 2.1.4 to 2.1.6. Choices the
//! standard leaves open are numbered in `docs/assumptions.md`.
//!
//! [`sign_rsa`] is for test keys only, unless the `getrandom` feature is on:
//! without it, signing is not blinded against timing attacks. The `latih-snap`
//! crate turns it on.

mod explain;
mod minify;
mod sign;
mod time;
mod verify;

pub use explain::{diagnose, explain, Diagnosis, Explanation, Key, Mistake};
pub use minify::{minify, UnterminatedString};
pub use sign::{sign_hmac, sign_rsa, verify_hmac, verify_rsa, KeyError};
pub use time::{jakarta_timestamp, unix_seconds};
pub use verify::{Callback, KeySlot, TokenRequest, TokenVerifier, Verified, Verifier, VerifyError};

use sha2::{Digest, Sha256};
use std::fmt;

/// What a signature covers. `Debug` hides the access token and the body, so
/// that neither ends up in a log.
#[derive(Clone, Copy)]
pub enum Signed<'a> {
    /// The access token request (RSA).
    Token { client_id: &'a str },
    /// A transaction with an access token (HMAC).
    Symmetric {
        request: Request<'a>,
        access_token: &'a str,
    },
    /// A transaction without an access token (RSA).
    Asymmetric { request: Request<'a> },
}

/// The signed parts of a transaction request.
#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub method: &'a str,
    /// Relative URL with its query, for example `/v1.0/qr/qr-mpm-query`.
    pub path: &'a str,
    pub body: &'a [u8],
}

impl fmt::Debug for Signed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Signed::Token { client_id } => f
                .debug_struct("Token")
                .field("client_id", client_id)
                .finish(),
            Signed::Symmetric { request, .. } => f
                .debug_struct("Symmetric")
                .field("request", request)
                .field("access_token", &"[hidden]")
                .finish(),
            Signed::Asymmetric { request } => f
                .debug_struct("Asymmetric")
                .field("request", request)
                .finish(),
        }
    }
}

impl fmt::Debug for Request<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

impl Signed<'_> {
    /// The string to sign.
    pub fn string_to_sign(&self, timestamp: &str) -> Result<String, UnterminatedString> {
        let hash = match self {
            Signed::Token { .. } => String::new(),
            Signed::Symmetric { request, .. } | Signed::Asymmetric { request } => {
                body_hash(request.body)?
            }
        };
        Ok(self.with_hash(&hash, timestamp))
    }

    /// The string to sign with a body hash the caller worked out.
    fn with_hash(&self, hash: &str, timestamp: &str) -> String {
        match self {
            Signed::Token { client_id } => format!("{client_id}|{timestamp}"),
            Signed::Symmetric {
                request: r,
                access_token,
            } => format!("{}:{}:{access_token}:{hash}:{timestamp}", r.method, r.path),
            Signed::Asymmetric { request: r } => {
                format!("{}:{}:{hash}:{timestamp}", r.method, r.path)
            }
        }
    }
}

/// Lowercase hex SHA-256 of the minified body.
pub fn body_hash(body: &[u8]) -> Result<String, UnterminatedString> {
    Ok(sha256_hex(&minify(body)?))
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
