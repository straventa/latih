//! SNAP BI signatures: build the string to sign, sign it, verify it, and
//! explain a wrong one. No file or network access, so it also runs in a browser.
//!
//! Source: SNAP security standard v1.0.2, sections 2.1.4 to 2.1.6. Choices the
//! standard leaves open are numbered in `docs/assumptions.md`.

mod explain;
mod minify;
mod sign;

pub use explain::{explain, Mistake};
pub use minify::{minify, UnterminatedString};
pub use sign::{sign_hmac, sign_rsa, verify_hmac, verify_rsa, KeyError};

use sha2::{Digest, Sha256};

/// What a signature covers.
#[derive(Clone, Copy, Debug)]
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
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub method: &'a str,
    /// Relative URL with its query, for example `/v1.0/qr/qr-mpm-query`.
    pub path: &'a str,
    pub body: &'a [u8],
}

impl Signed<'_> {
    /// The string to sign.
    pub fn string_to_sign(&self, timestamp: &str) -> Result<String, UnterminatedString> {
        Ok(match self {
            Signed::Token { client_id } => format!("{client_id}|{timestamp}"),
            Signed::Symmetric {
                request: r,
                access_token,
            } => {
                let hash = body_hash(r.body)?;
                format!("{}:{}:{access_token}:{hash}:{timestamp}", r.method, r.path)
            }
            Signed::Asymmetric { request: r } => {
                let hash = body_hash(r.body)?;
                format!("{}:{}:{hash}:{timestamp}", r.method, r.path)
            }
        })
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
