//! Signing what an app sends, and callbacks for the tests of your handler.

use crate::{timestamp, Callback, KeyError, Request, Signed};
use latih_core::{sign_hmac, sign_rsa};
use std::fmt;
use std::time::SystemTime;

/// Headers to send. `Debug` shows only their names: one may hold a token.
#[derive(Clone, PartialEq, Eq)]
pub struct Headers(Vec<(&'static str, String)>);

impl Headers {
    /// Names and values, in order.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.0.iter().map(|(name, value)| (*name, value.as_str()))
    }

    /// The value of a header, without regard to case.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    }
}

impl fmt::Debug for Headers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.iter().map(|(name, _)| name))
            .finish()
    }
}

/// What signs a transaction. `Debug` shows only which of the two it is.
#[derive(Clone, Copy)]
pub enum SigningKey<'a> {
    /// The client secret and an access token.
    Hmac {
        client_secret: &'a str,
        access_token: &'a str,
    },
    /// Your RSA private key (PKCS#8 PEM), without an access token.
    Rsa { private_key: &'a str },
}

impl fmt::Debug for SigningKey<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SigningKey::Hmac { .. } => "Hmac",
            SigningKey::Rsa { .. } => "Rsa",
        })
    }
}

/// Why nothing was signed. Holds no key, secret, token or body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignError {
    /// The key or secret cannot be used.
    Key(KeyError),
    /// HMAC needs an access token, and it is blank.
    NoAccessToken,
    /// The body ends inside a JSON string.
    MalformedBody,
}

impl fmt::Display for SignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SignError::Key(error) => error.fmt(f),
            SignError::NoAccessToken => f.write_str("the access token is blank"),
            SignError::MalformedBody => f.write_str("the body ends inside a JSON string"),
        }
    }
}

impl std::error::Error for SignError {}

impl From<KeyError> for SignError {
    fn from(error: KeyError) -> Self {
        SignError::Key(error)
    }
}

/// The headers of an access token request (service 73): Content-Type,
/// X-TIMESTAMP, X-CLIENT-KEY and X-SIGNATURE.
pub fn sign_token_request(
    client_id: &str,
    private_key: &str,
    now: SystemTime,
) -> Result<Headers, SignError> {
    let timestamp = timestamp(now);
    let signature = sign_rsa(private_key, &format!("{client_id}|{timestamp}"))?;
    Ok(Headers(vec![
        ("Content-Type", "application/json".into()),
        ("X-TIMESTAMP", timestamp),
        ("X-CLIENT-KEY", client_id.into()),
        ("X-SIGNATURE", signature),
    ]))
}

/// The signed headers of a transaction: Content-Type, X-TIMESTAMP, X-SIGNATURE
/// and, with HMAC, Authorization. Send exactly `request.body`. Add X-PARTNER-ID,
/// X-EXTERNAL-ID and CHANNEL-ID yourself: no signature covers them.
pub fn sign_transaction(
    request: &Request<'_>,
    key: SigningKey<'_>,
    now: SystemTime,
) -> Result<Headers, SignError> {
    let timestamp = timestamp(now);
    let signed = match key {
        SigningKey::Hmac { access_token, .. } => {
            if access_token.trim().is_empty() {
                return Err(SignError::NoAccessToken);
            }
            Signed::Symmetric {
                request: *request,
                access_token,
            }
        }
        SigningKey::Rsa { .. } => Signed::Asymmetric { request: *request },
    };
    let string = signed
        .string_to_sign(&timestamp)
        .map_err(|_| SignError::MalformedBody)?;
    let (signature, authorization) = match key {
        SigningKey::Hmac {
            client_secret,
            access_token,
        } => (
            sign_hmac(client_secret, &string)?,
            Some(format!("Bearer {access_token}")),
        ),
        SigningKey::Rsa { private_key } => (sign_rsa(private_key, &string)?, None),
    };
    let mut headers = vec![
        ("Content-Type", "application/json".into()),
        ("X-TIMESTAMP", timestamp),
        ("X-SIGNATURE", signature),
    ];
    headers.extend(authorization.map(|value| ("Authorization", value)));
    Ok(Headers(headers))
}

/// A callback for the tests of your handler. `Debug` hides header values and
/// body.
#[derive(Clone)]
#[non_exhaustive]
pub struct SignedCallback {
    /// The path and query it was signed for.
    pub path: String,
    /// The headers a provider would send.
    pub headers: Headers,
    /// The body it was signed for.
    pub body: Vec<u8>,
}

impl SignedCallback {
    /// Ready for [`Verifier::verify`](crate::Verifier::verify).
    pub fn callback(&self) -> Callback<'_> {
        Callback {
            method: "POST",
            path: &self.path,
            timestamp: self.headers.get("X-TIMESTAMP"),
            signature: self.headers.get("X-SIGNATURE"),
            authorization: self.headers.get("Authorization"),
            body: &self.body,
        }
    }
}

impl fmt::Debug for SignedCallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedCallback")
            .field("path", &self.path)
            .field("headers", &self.headers)
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

/// For tests: a POST callback signed as a provider would.
pub fn signed_callback(
    path: &str,
    body: &[u8],
    key: SigningKey<'_>,
    now: SystemTime,
) -> Result<SignedCallback, SignError> {
    let request = Request {
        method: "POST",
        path,
        body,
    };
    let mut headers = sign_transaction(&request, key, now)?;
    headers.0.extend([
        ("X-PARTNER-ID", "test-partner".into()),
        ("X-EXTERNAL-ID", "1".into()),
        ("CHANNEL-ID", "95221".into()),
    ]);
    Ok(SignedCallback {
        path: path.into(),
        headers,
        body: body.to_vec(),
    })
}
