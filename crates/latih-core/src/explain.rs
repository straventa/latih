use crate::sign::ParsedKey;
use crate::{body_hash, minify, sha256_hex, KeyError, Request, Signed};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::fmt;

/// What the signature is checked with. `Debug` hides the secret.
#[derive(Clone, Copy)]
pub enum Key<'a> {
    /// The signer's RSA public key in PEM.
    RsaPublic(&'a str),
    /// The client secret, for HMAC.
    Secret(&'a str),
}

impl fmt::Debug for Key<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Key::RsaPublic(_) => "RsaPublic([hidden])",
            Key::Secret(_) => "Secret([hidden])",
        })
    }
}

/// Why a signature did or did not verify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Explanation {
    Valid,
    Mistake(Mistake),
    /// The body ends inside a JSON string.
    MalformedBody,
    SignatureNotBase64,
    /// The signature is right but written in hex; it must be base64.
    SignatureIsHex,
    /// No known mistake fits: a wrong key or secret is the likely cause.
    Unknown,
}

impl fmt::Display for Explanation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Explanation::Valid => f.write_str("the signature is correct"),
            Explanation::Mistake(mistake) => mistake.fmt(f),
            Explanation::MalformedBody => f.write_str("the body ends inside a JSON string"),
            Explanation::SignatureNotBase64 => f.write_str("the signature is not base64"),
            Explanation::SignatureIsHex => {
                f.write_str("the signature is in hex; send it in base64")
            }
            Explanation::Unknown => f.write_str(
                "the signature does not match; check the key or secret and the string to sign",
            ),
        }
    }
}

/// A known way to get the string to sign wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mistake {
    NewlineSeparator,
    ColonSeparator,
    NoSeparator,
    BodyNotMinified,
    UppercaseHash,
    LowercaseMethod,
    QueryMissing,
    BearerInToken,
    TokenMissing,
    EscapedSlashes,
    PathPrefix,
    FullUrl,
}

impl fmt::Display for Mistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Mistake::NewlineSeparator => {
                "client ID and timestamp were joined with a newline; use \"|\""
            }
            Mistake::ColonSeparator => "client ID and timestamp were joined with \":\"; use \"|\"",
            Mistake::NoSeparator => "client ID and timestamp were joined with nothing; use \"|\"",
            Mistake::BodyNotMinified => {
                "the body was hashed with its whitespace; minify it before hashing"
            }
            Mistake::UppercaseHash => "the body hash is in uppercase hex; use lowercase",
            Mistake::LowercaseMethod => "the HTTP method is in lowercase; use uppercase",
            Mistake::QueryMissing => "the query is missing from the path; include it",
            Mistake::BearerInToken => "the token includes \"Bearer \"; use the token alone",
            Mistake::TokenMissing => {
                "the access token is missing from the string; the symmetric form needs it"
            }
            Mistake::EscapedSlashes => {
                "\"/\" is escaped as \"\\/\" in the signed body or the sent one, but not both"
            }
            Mistake::PathPrefix => "the path has an extra prefix; sign the relative path only",
            Mistake::FullUrl => "the full URL was signed; sign the relative path only",
        })
    }
}

/// What `explain` found, and the string the sender signed when the mistake is
/// a known one. That string may hold an access token.
pub type Diagnosis = (Explanation, Option<String>);

/// Checks `signature`, as received, and finds the known mistake if it is wrong.
/// `base_url` is what the signer may have put before the path, for example
/// `https://example.com/api` or `/api`. An error means the key is unusable.
pub fn explain(
    signed: &Signed<'_>,
    timestamp: &str,
    signature: &str,
    key: Key<'_>,
    base_url: Option<&str>,
) -> Result<Explanation, KeyError> {
    diagnose(signed, timestamp, signature, key, base_url).map(|(found, _)| found)
}

/// Like `explain`, and also says which string was signed by mistake.
pub fn diagnose(
    signed: &Signed<'_>,
    timestamp: &str,
    signature: &str,
    key: Key<'_>,
    base_url: Option<&str>,
) -> Result<Diagnosis, KeyError> {
    let key = match key {
        Key::RsaPublic(pem) => ParsedKey::rsa(pem)?,
        Key::Secret(secret) => ParsedKey::hmac(secret)?,
    };
    let Ok(expected) = signed.string_to_sign(timestamp) else {
        return Ok((Explanation::MalformedBody, None));
    };
    let decoded = STANDARD.decode(signature).ok();
    if decoded
        .as_ref()
        .is_some_and(|bytes| key.matches(&expected, bytes))
    {
        return Ok((Explanation::Valid, None));
    }
    // Hex digits are also base64 characters, so this comes before the next check.
    if from_hex(signature).is_some_and(|bytes| key.matches(&expected, &bytes)) {
        return Ok((Explanation::SignatureIsHex, None));
    }
    let Some(bytes) = decoded.filter(|bytes| !bytes.is_empty()) else {
        return Ok((Explanation::SignatureNotBase64, None));
    };
    Ok(candidates(signed, timestamp, base_url)
        .into_iter()
        .find(|(_, string)| key.matches(string, &bytes))
        .map_or((Explanation::Unknown, None), |(mistake, string)| {
            (Explanation::Mistake(mistake), Some(string))
        }))
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| char::from(b).to_digit(16);
    let pairs = text.as_bytes().chunks(2);
    pairs
        .map(|pair| match *pair {
            [high, low] => u8::try_from(digit(high)? * 16 + digit(low)?).ok(),
            _ => None,
        })
        .collect()
}

/// The minified body with every `/` written as `\/`, and with every `\/`
/// written as `/`. Valid JSON has a slash only inside a string.
fn with_other_slashes(body: &[u8]) -> [Vec<u8>; 2] {
    let (mut escaped, mut plain) = (Vec::new(), Vec::new());
    let mut after_backslash = false;
    for &b in body {
        if b == b'/' {
            if after_backslash {
                plain.pop();
            } else {
                escaped.push(b'\\');
            }
        }
        escaped.push(b);
        plain.push(b);
        after_backslash = b == b'\\' && !after_backslash;
    }
    [escaped, plain]
}

fn candidates(signed: &Signed<'_>, ts: &str, base_url: Option<&str>) -> Vec<(Mistake, String)> {
    let (request, token) = match *signed {
        Signed::Token { client_id: id } => {
            return vec![
                (Mistake::NewlineSeparator, format!("{id}\n{ts}")),
                (Mistake::ColonSeparator, format!("{id}:{ts}")),
                (Mistake::NoSeparator, format!("{id}{ts}")),
            ]
        }
        Signed::Symmetric {
            request,
            access_token,
        } => (request, Some(access_token)),
        Signed::Asymmetric { request } => (request, None),
    };
    let (Ok(hash), Ok(small)) = (body_hash(request.body), minify(request.body)) else {
        return Vec::new();
    };
    let Request { method, path, body } = request;
    let join = |method: &str, path: &str, token: Option<&str>, hash: &str| match token {
        Some(token) => format!("{method}:{path}:{token}:{hash}:{ts}"),
        None => format!("{method}:{path}:{hash}:{ts}"),
    };
    let mut all = vec![
        (
            Mistake::BodyNotMinified,
            join(method, path, token, &sha256_hex(body)),
        ),
        (
            Mistake::UppercaseHash,
            join(method, path, token, &hash.to_uppercase()),
        ),
        (
            Mistake::LowercaseMethod,
            join(&method.to_lowercase(), path, token, &hash),
        ),
    ];
    if let Some((bare, _)) = path.split_once('?') {
        all.push((Mistake::QueryMissing, join(method, bare, token, &hash)));
    }
    if let Some(token) = token {
        let bearer = format!("Bearer {token}");
        all.push((
            Mistake::BearerInToken,
            join(method, path, Some(&bearer), &hash),
        ));
        all.push((Mistake::TokenMissing, join(method, path, None, &hash)));
    }
    for body in with_other_slashes(&small) {
        let string = join(method, path, token, &sha256_hex(&body));
        all.push((Mistake::EscapedSlashes, string));
    }
    if let Some(base) = base_url.map(|base| base.trim_end_matches('/')) {
        let prefix = match base.split_once("://") {
            Some((_, rest)) => {
                let url = format!("{base}{path}");
                all.push((Mistake::FullUrl, join(method, &url, token, &hash)));
                rest.find('/').map(|at| &rest[at..])
            }
            None => Some(base).filter(|base| base.starts_with('/')),
        };
        if let Some(prefix) = prefix {
            let longer = format!("{prefix}{path}");
            all.push((Mistake::PathPrefix, join(method, &longer, token, &hash)));
        }
    }
    all
}
