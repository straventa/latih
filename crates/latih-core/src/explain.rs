use crate::{body_hash, sha256_hex, Request, Signed};
use std::fmt;

/// A known way to get the string to sign wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
        })
    }
}

/// Finds the known mistake behind a signature that did not verify. `matches`
/// says whether the received signature fits a string. `None` means no known
/// mistake fits: a wrong key or secret is then the likely cause.
pub fn explain(
    signed: &Signed<'_>,
    timestamp: &str,
    matches: impl Fn(&str) -> bool,
) -> Option<Mistake> {
    candidates(signed, timestamp)
        .into_iter()
        .find(|(_, string)| matches(string))
        .map(|(mistake, _)| mistake)
}

fn candidates(signed: &Signed<'_>, ts: &str) -> Vec<(Mistake, String)> {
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
    let Ok(hash) = body_hash(request.body) else {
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
    all
}
