//! Verifies incoming requests: transaction callbacks and token requests.

use crate::sign::ParsedKey;
use crate::time::unix_seconds;
use crate::{minify, KeyError, Request, Signed};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::fmt;

/// How far a token request's timestamp may be from now, either way.
const TOKEN_MAX_AGE_SECONDS: u64 = 5 * 60;

/// Which key matched. `Next` means the sender has already changed keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySlot {
    Current,
    Next,
}

/// Why a request was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VerifyError {
    /// No `X-SIGNATURE`, or an empty one.
    MissingSignature,
    /// No `X-TIMESTAMP`, or an empty one.
    MissingTimestamp,
    /// HMAC only: no `Authorization: Bearer` token.
    MissingToken,
    /// Token requests only: the client ID is not the expected one.
    WrongClientId,
    /// The timestamp is not like `2026-01-15T10:00:00+07:00`: ISO 8601 with
    /// seconds and an offset (A4).
    MalformedTimestamp,
    /// Token requests only: the timestamp is more than 5 minutes from now.
    StaleTimestamp,
    /// The body ends inside a JSON string.
    MalformedBody,
    BadSignature,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            VerifyError::MissingSignature => "the signature is missing or empty",
            VerifyError::MissingTimestamp => "the timestamp is missing or empty",
            VerifyError::MissingToken => "the bearer access token is missing",
            VerifyError::WrongClientId => "the client ID is not the expected one",
            VerifyError::MalformedTimestamp => "the timestamp is not ISO 8601 with an offset",
            VerifyError::StaleTimestamp => "the timestamp is more than 5 minutes from now",
            VerifyError::MalformedBody => "the body ends inside a JSON string",
            VerifyError::BadSignature => "the signature does not match",
        })
    }
}

impl std::error::Error for VerifyError {}

/// The current key and, while keys are being changed, the next one.
struct Keys {
    current: ParsedKey,
    next: Option<ParsedKey>,
}

impl Keys {
    fn new(
        current: &str,
        next: Option<&str>,
        parse: fn(&str) -> Result<ParsedKey, KeyError>,
    ) -> Result<Self, KeyError> {
        Ok(Keys {
            current: parse(current)?,
            next: next.map(parse).transpose()?,
        })
    }

    fn matching(&self, string_to_sign: &str, signature: &[u8]) -> Option<KeySlot> {
        if self.current.matches(string_to_sign, signature) {
            return Some(KeySlot::Current);
        }
        self.next
            .as_ref()
            .filter(|key| key.matches(string_to_sign, signature))
            .map(|_| KeySlot::Next)
    }
}

/// A transaction callback as received. `Debug` hides the headers that carry
/// secrets, and the body.
#[derive(Clone, Copy)]
pub struct Callback<'a> {
    pub method: &'a str,
    /// Relative URL with its query, exactly as received.
    pub path: &'a str,
    /// `X-TIMESTAMP`.
    pub timestamp: Option<&'a str>,
    /// `X-SIGNATURE`. If a request carries this header more than once, the
    /// caller must decide what to do before calling; refusing it is safest.
    pub signature: Option<&'a str>,
    /// The `Authorization` header, `Bearer <token>`. Used with HMAC only.
    pub authorization: Option<&'a str>,
    /// The raw bytes received.
    pub body: &'a [u8],
}

impl fmt::Debug for Callback<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Callback")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("timestamp", &self.timestamp)
            .field("body_bytes", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// A callback whose signature is right.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Verified {
    /// The exact bytes the signature covers. Parse these, not the received ones.
    pub body: Vec<u8>,
    pub key: KeySlot,
    /// The token the signature covers, with HMAC; `None` with RSA. Look this
    /// one up, rather than reading `Authorization` again.
    pub access_token: Option<String>,
}

impl fmt::Debug for Verified {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Verified")
            .field("body_bytes", &self.body.len())
            .field("key", &self.key)
            .field(
                "access_token",
                &self.access_token.as_ref().map(|_| "[hidden]"),
            )
            .finish()
    }
}

/// Verifies transaction callbacks. The developer chooses RSA or HMAC; it is
/// never guessed from the request. There is no age limit on a callback, because
/// a provider may resend the same one for hours.
///
/// A right signature does not say which merchant a callback is for: a provider
/// may use one key for all of them. Match `originalReferenceNo` to the one the
/// provider returned for the order, not only your own reference.
pub struct Verifier {
    keys: Keys,
    /// HMAC signs the access token too; RSA does not.
    symmetric: bool,
}

impl Verifier {
    /// For callbacks signed with the sender's RSA private key. Takes public
    /// keys in PEM.
    pub fn rsa(current: &str, next: Option<&str>) -> Result<Self, KeyError> {
        Ok(Verifier {
            keys: Keys::new(current, next, ParsedKey::rsa)?,
            symmetric: false,
        })
    }

    /// For callbacks signed with HMAC and the client secret.
    pub fn hmac(current: &str, next: Option<&str>) -> Result<Self, KeyError> {
        Ok(Verifier {
            keys: Keys::new(current, next, ParsedKey::hmac)?,
            symmetric: true,
        })
    }

    /// Tries the received bytes as they are, then the minified body. With
    /// HMAC, this says nothing about whether the access token was ever issued:
    /// check [`Verified::access_token`] afterwards.
    pub fn verify(&self, callback: &Callback<'_>) -> Result<Verified, VerifyError> {
        let signature = present(callback.signature).ok_or(VerifyError::MissingSignature)?;
        let timestamp = present(callback.timestamp).ok_or(VerifyError::MissingTimestamp)?;
        // Only the form is checked: without it, a path that holds `:` lets one
        // signature fit two requests (A4).
        unix_seconds(timestamp).ok_or(VerifyError::MalformedTimestamp)?;
        let token = if self.symmetric {
            let token = callback.authorization.and_then(bearer);
            Some(token.ok_or(VerifyError::MissingToken)?)
        } else {
            None
        };
        let signature = STANDARD
            .decode(signature)
            .map_err(|_| VerifyError::BadSignature)?;
        let matching = |body: &[u8]| {
            let hash = crate::sha256_hex(body);
            let request = Request {
                method: callback.method,
                path: callback.path,
                body,
            };
            let signed = match token {
                Some(access_token) => Signed::Symmetric {
                    request,
                    access_token,
                },
                None => Signed::Asymmetric { request },
            };
            let string = signed.with_hash(&hash, timestamp);
            self.keys.matching(&string, &signature).map(|key| Verified {
                body: body.to_vec(),
                key,
                access_token: token.map(str::to_owned),
            })
        };
        let received = callback.body;
        if let Some(verified) = matching(received) {
            return Ok(verified);
        }
        let small = minify(received).map_err(|_| VerifyError::MalformedBody)?;
        matching(&small).ok_or(VerifyError::BadSignature)
    }
}

impl fmt::Debug for Verifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Verifier")
            .field("mode", &if self.symmetric { "HMAC" } else { "RSA" })
            .field("has_next", &self.keys.next.is_some())
            .finish_non_exhaustive()
    }
}

/// The signed parts of an access token request.
#[derive(Clone, Copy)]
pub struct TokenRequest<'a> {
    /// `X-CLIENT-KEY`.
    pub client_id: &'a str,
    /// `X-TIMESTAMP`.
    pub timestamp: Option<&'a str>,
    /// `X-SIGNATURE`. A repeated header is for the caller to refuse.
    pub signature: Option<&'a str>,
}

impl fmt::Debug for TokenRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenRequest")
            .field("client_id", &self.client_id)
            .field("timestamp", &self.timestamp)
            .finish_non_exhaustive()
    }
}

/// Verifies access token requests, which are always signed with RSA.
pub struct TokenVerifier {
    client_id: String,
    keys: Keys,
}

impl TokenVerifier {
    /// Takes the ID of the one client to accept, and that client's public
    /// keys in PEM. A signature alone does not say whom a request was meant
    /// for, so a request with another `X-CLIENT-KEY` is refused.
    pub fn new(client_id: &str, current: &str, next: Option<&str>) -> Result<Self, KeyError> {
        Ok(TokenVerifier {
            client_id: client_id.to_owned(),
            keys: Keys::new(current, next, ParsedKey::rsa)?,
        })
    }

    /// `now` is the current time in seconds since 1970-01-01 UTC.
    pub fn verify_token_request(
        &self,
        request: &TokenRequest<'_>,
        now: i64,
    ) -> Result<KeySlot, VerifyError> {
        let signature = present(request.signature).ok_or(VerifyError::MissingSignature)?;
        let timestamp = present(request.timestamp).ok_or(VerifyError::MissingTimestamp)?;
        if request.client_id != self.client_id {
            return Err(VerifyError::WrongClientId);
        }
        let sent = unix_seconds(timestamp).ok_or(VerifyError::MalformedTimestamp)?;
        if now.abs_diff(sent) > TOKEN_MAX_AGE_SECONDS {
            return Err(VerifyError::StaleTimestamp);
        }
        let string = format!("{}|{timestamp}", request.client_id);
        STANDARD
            .decode(signature)
            .ok()
            .and_then(|signature| self.keys.matching(&string, &signature))
            .ok_or(VerifyError::BadSignature)
    }
}

impl fmt::Debug for TokenVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenVerifier")
            .field("has_next", &self.keys.next.is_some())
            .finish_non_exhaustive()
    }
}

/// A header value that is there and not blank.
fn present(header: Option<&str>) -> Option<&str> {
    header.filter(|value| !value.trim().is_empty())
}

/// The token in `Bearer <token>`.
fn bearer(authorization: &str) -> Option<&str> {
    let (scheme, token) = authorization.split_once(' ')?;
    let token = token.trim();
    // With `:` in it, part of the signed path could pass for the token.
    let whole = !token.is_empty() && !token.contains(':');
    (scheme.eq_ignore_ascii_case("Bearer") && whole).then_some(token)
}
