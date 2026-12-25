//! The route for every SNAP call from the app: limits, signature, token,
//! headers, `X-EXTERNAL-ID`, then the product. Also the helpers products use to
//! read a request and to reply.

use crate::core::{push_bounded, Core, TOKEN_SECONDS};
use crate::products::Products;
use crate::view::{Money, RequestEntry};
use crate::{time, Headers, Millis, NextReply, Request, Response};
use latih_core::{
    explain, Callback, Explanation, Key, Signed, TokenRequest, TokenVerifier, Verifier, VerifyError,
};
use serde_json::{json, Map, Value};

const TOKEN_PATH: &str = "/v1.0/access-token/b2b";

/// A successful reply. `body` gets `responseCode` and `responseMessage` added.
pub(crate) struct Success {
    pub status: u16,
    pub body: Map<String, Value>,
}

impl Success {
    /// `200`, with the members of a JSON object.
    pub fn ok(body: Value) -> Success {
        let body = match body {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        Success { status: 200, body }
    }
}

/// A refusal: HTTP status and SNAP case code.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fail(pub u16, pub u8);

pub(crate) const BAD_REQUEST: Fail = Fail(400, 0);
pub(crate) const BAD_FORMAT: Fail = Fail(400, 1);
pub(crate) const MISSING: Fail = Fail(400, 2);
const UNAUTHORIZED: Fail = Fail(401, 0);
const BAD_TOKEN: Fail = Fail(401, 1);

/// A transaction request that passed every shared check.
pub(crate) struct Call {
    /// The JSON object the signature covers.
    pub body: Value,
    pub external_id: String,
}

impl Call {
    /// A string of at most `max` characters, if it is there and not empty.
    pub fn text(&self, name: &str, max: usize) -> Result<Option<&str>, Fail> {
        match self.body.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.is_empty() => Ok(None),
            Some(Value::String(s)) if s.chars().count() <= max => Ok(Some(s)),
            Some(_) => Err(BAD_FORMAT),
        }
    }

    pub fn required(&self, name: &str, max: usize) -> Result<&str, Fail> {
        self.text(name, max)?.ok_or(MISSING)
    }

    /// A money object in IDR with two decimals. Zero is accepted: the product
    /// refuses it where it makes no sense.
    pub fn money(&self, name: &str) -> Result<Option<Money>, Fail> {
        let object = match self.body.get(name) {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Object(object)) => object,
            Some(_) => return Err(BAD_FORMAT),
        };
        let part = |key: &str| match object.get(key) {
            None => Err(MISSING),
            Some(v) => v.as_str().ok_or(BAD_FORMAT),
        };
        let (value, currency) = (part("value")?, part("currency")?);
        Money::parse(value)
            .filter(|_| currency == "IDR")
            .map(Some)
            .ok_or(BAD_FORMAT)
    }

    /// An ISO 8601 time with an offset.
    pub fn time(&self, name: &str) -> Result<Option<Millis>, Fail> {
        self.text(name, 35)?
            .map(|s| time::parse(s).ok_or(BAD_FORMAT))
            .transpose()
    }
}

/// What a product does with a call.
pub(crate) type Handler<S> = fn(&mut S, &mut Core, &Call) -> Result<Success, Fail>;

/// One route of a product.
pub(crate) struct Route<S> {
    pub method: &'static str,
    /// Without a query.
    pub path: &'static str,
    /// The two digit SNAP service code.
    pub service: &'static str,
    pub run: Handler<S>,
}

/// The reply before it is written out.
struct Reply {
    status: u16,
    body: Map<String, Value>,
    mistake: Option<String>,
    delay_ms: u64,
}

fn message(status: u16, case: u8) -> &'static str {
    match (status, case) {
        (200, _) => "Successful",
        (202, _) => "Request in progress",
        (400, 1) => "Invalid field format",
        (400, 2) => "Invalid mandatory field",
        (400, _) => "Bad request",
        (401, 1) => "Invalid token",
        (401, _) => "Unauthorized",
        (403, 0) => "Transaction expired",
        (403, 2) => "Exceeds transaction amount limit",
        (403, 14) => "Insufficient funds",
        (403, 15) => "Transaction not permitted",
        (403, 18) => "Inactive account",
        (404, 0) => "Invalid transaction status",
        (404, 1) => "Transaction not found",
        (404, 8) => "Invalid merchant",
        (404, 11) => "Invalid account",
        (404, 12) => "Invalid bill or virtual account",
        (404, 13) => "Invalid amount",
        (404, 14) => "Paid bill",
        (404, 16) => "Partner not found",
        (404, 18) => "Inconsistent request",
        (404, 19) => "Invalid bill or virtual account",
        (404, _) => "Not found",
        (405, _) => "Requested operation is not allowed",
        (409, 1) => "Duplicate partnerReferenceNo",
        (409, _) => "Conflict",
        (429, _) => "Too many requests",
        (500, 1) => "Internal server error",
        (500, 2) => "External server error",
        (500, _) => "General error",
        (504, _) => "Timeout",
        _ => "Error",
    }
}

fn reply(service: &str, status: u16, case: u8, mut body: Map<String, Value>) -> Reply {
    body.insert(
        "responseCode".into(),
        format!("{status}{service}{case:02}").into(),
    );
    body.insert("responseMessage".into(), message(status, case).into());
    Reply {
        status,
        body,
        mistake: None,
        delay_ms: 0,
    }
}

fn fail(service: &str, Fail(status, case): Fail) -> Reply {
    reply(service, status, case, Map::new())
}

/// A refusal that says in plain English what was wrong.
fn refuse(service: &str, failure: Fail, mistake: impl Into<String>) -> Reply {
    let mistake = mistake.into();
    let mut r = fail(service, failure);
    r.body
        .insert("additionalInfo".into(), json!({ "mistake": mistake }));
    r.mistake = Some(mistake);
    r
}

/// A 401 for a wrong signature, with the string that was expected to be signed.
fn wrong_signature(service: &str, found: Explanation, signed: &Signed, timestamp: &str) -> Reply {
    let mut r = refuse(service, UNAUTHORIZED, explanation(found));
    let string = signed.string_to_sign(timestamp).ok();
    if let (Some(string), Some(info)) = (string, r.body.get_mut("additionalInfo")) {
        info["stringToSign"] = string.into();
    }
    r
}

fn explanation(found: Explanation) -> String {
    match found {
        Explanation::Mistake(mistake) => mistake.to_string(),
        Explanation::MalformedBody => "the body ends inside a JSON string".into(),
        Explanation::SignatureNotBase64 => "the signature is not base64".into(),
        Explanation::SignatureIsHex => "the signature is in hex; send it in base64".into(),
        Explanation::Valid | Explanation::Unknown => {
            "the signature does not match; check the key or secret and the string to sign".into()
        }
    }
}

pub(crate) fn handle(core: &mut Core, products: &mut Products, request: &Request) -> Response {
    let path = request.path.split('?').next().unwrap_or_default();
    let method = request.method.as_str();
    let token_route = method == "POST" && path == TOKEN_PATH;
    let route = products.route(method, path);
    let service = match route {
        _ if token_route => "73",
        Some((service, _)) => service,
        None => "00",
    };
    // Every request is counted, whatever is wrong with it.
    let reply = if !core.count_request() {
        fail(service, Fail(429, 0))
    } else if !token_route && route.is_none() {
        fail(service, Fail(404, 0))
    } else if request.body.len() > core.config.limits.max_body {
        fail(service, BAD_REQUEST)
    } else if let Some(refusal) = browser_or_repeated(service, &request.headers) {
        refusal
    } else if let Some((_, run)) = route {
        transaction(core, products, request, service, run)
    } else {
        token(core, request)
    };
    finish(core, request, reply)
}

fn browser_or_repeated(service: &str, headers: &Headers) -> Option<Reply> {
    if headers
        .all("ORIGIN")
        .any(|o| o.contains("://") || o == "null")
    {
        return Some(refuse(
            service,
            UNAUTHORIZED,
            "browser requests are refused",
        ));
    }
    [
        "X-SIGNATURE",
        "X-TIMESTAMP",
        "Authorization",
        "X-EXTERNAL-ID",
        "X-PARTNER-ID",
    ]
    .into_iter()
    .find(|name| headers.all(name).count() > 1)
    .map(|name| refuse(service, BAD_FORMAT, format!("{name} is sent twice")))
}

fn finish(core: &mut Core, request: &Request, reply: Reply) -> Response {
    let body = Value::Object(reply.body).to_string().into_bytes();
    let mut headers = Headers::default();
    headers.push("Content-Type", "application/json");
    headers.push("X-TIMESTAMP", time::format(core.now()));
    let logged = if request.body.len() > core.config.limits.max_body {
        "[too large]".into()
    } else {
        core.log_text(&request.body)
    };
    let entry = RequestEntry {
        at: time::format(core.now()),
        method: core.log_name(request.method.as_bytes()),
        path: core.log_text(request.path.as_bytes()),
        headers: core.log_headers(&request.headers),
        body: logged,
        status: reply.status,
        reply: core.log_text(&body),
        mistake: reply.mistake,
    };
    let max = core.config.limits.max_log;
    push_bounded(&mut core.requests, entry, max);
    Response {
        status: reply.status,
        headers,
        body,
        delay_ms: reply.delay_ms,
    }
}

/// The access token request (service 73).
fn token(core: &mut Core, request: &Request) -> Reply {
    const S: &str = "73";
    let header = |name| request.headers.get(name).filter(|v| !v.trim().is_empty());
    let Some(client_id) = header("X-CLIENT-KEY") else {
        return refuse(S, MISSING, "X-CLIENT-KEY is missing");
    };
    let (timestamp, signature) = (header("X-TIMESTAMP"), header("X-SIGNATURE"));
    // The age of the timestamp is judged by the real clock, which the app shares.
    let now = i64::try_from(core.real_now / 1000).unwrap_or(i64::MAX);
    let token_request = TokenRequest {
        client_id,
        timestamp,
        signature,
    };
    let public = &core.config.app_public_key;
    let checked = TokenVerifier::new(&core.config.client_id, public, None)
        .map(|v| v.verify_token_request(&token_request, now))
        .unwrap_or(Err(VerifyError::BadSignature));
    if let Err(error) = checked {
        return match error {
            VerifyError::MissingSignature | VerifyError::MissingTimestamp => {
                refuse(S, MISSING, error.to_string())
            }
            VerifyError::MalformedTimestamp => refuse(S, BAD_FORMAT, error.to_string()),
            VerifyError::BadSignature => {
                let found = explain(
                    &Signed::Token { client_id },
                    timestamp.unwrap_or_default(),
                    signature.unwrap_or_default(),
                    Key::RsaPublic(public),
                    None,
                )
                .unwrap_or(Explanation::Unknown);
                let signed = Signed::Token { client_id };
                wrong_signature(S, found, &signed, timestamp.unwrap_or_default())
            }
            _ => refuse(S, UNAUTHORIZED, error.to_string()),
        };
    }
    if let Some(early) = take_error(core, S) {
        return early;
    }
    let Ok(body @ Value::Object(_)) = serde_json::from_slice::<Value>(&request.body) else {
        return fail(S, BAD_FORMAT);
    };
    match body.get("grantType").and_then(Value::as_str) {
        Some("client_credentials") => {}
        Some(_) => return fail(S, BAD_FORMAT),
        None => return fail(S, MISSING),
    }
    let success = json!({
        "accessToken": core.issue_token(),
        "tokenType": "Bearer",
        "expiresIn": TOKEN_SECONDS.to_string(),
    });
    let success = Success::ok(success);
    after(core, S, reply(S, success.status, 0, success.body))
}

/// Checks the signature and gives back the bytes it covers.
fn verify(core: &Core, service: &str, request: &Request) -> Result<Vec<u8>, Reply> {
    let header = |name| request.headers.get(name).filter(|v| !v.trim().is_empty());
    let (timestamp, signature) = (header("X-TIMESTAMP"), header("X-SIGNATURE"));
    let (Some(timestamp), Some(signature)) = (timestamp, signature) else {
        return Err(refuse(
            service,
            MISSING,
            "X-TIMESTAMP or X-SIGNATURE is missing",
        ));
    };
    if time::parse(timestamp).is_none() {
        let why = "X-TIMESTAMP is not ISO 8601 with an offset";
        return Err(refuse(service, BAD_FORMAT, why));
    }
    // The app chooses the form: HMAC with a token, RSA without (A26).
    let authorization = header("Authorization");
    let hmac = authorization.is_some();
    let token = authorization
        .and_then(|a| a.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
        .map(|(_, token)| token.trim())
        .filter(|token| !token.is_empty());
    let key = if hmac {
        Key::Secret(&core.config.client_secret)
    } else {
        Key::RsaPublic(&core.config.app_public_key)
    };
    let verifier = match key {
        Key::Secret(secret) => Verifier::hmac(secret, None),
        Key::RsaPublic(pem) => Verifier::rsa(pem, None),
    };
    // The config was checked, so only a damaged saved state gets here.
    let verifier = verifier.map_err(|_| fail(service, Fail(500, 0)))?;
    let callback = Callback {
        method: &request.method,
        path: &request.path,
        timestamp: Some(timestamp),
        signature: Some(signature),
        authorization,
        body: &request.body,
    };
    let verified = verifier.verify(&callback).map_err(|error| match error {
        VerifyError::MissingToken => refuse(
            service,
            BAD_TOKEN,
            "Authorization must be Bearer and an access token",
        ),
        VerifyError::MalformedBody => refuse(service, BAD_REQUEST, error.to_string()),
        _ => {
            let part = latih_core::Request {
                method: &request.method,
                path: &request.path,
                body: &request.body,
            };
            let signed = match token {
                Some(access_token) => Signed::Symmetric {
                    request: part,
                    access_token,
                },
                None => Signed::Asymmetric { request: part },
            };
            let found =
                explain(&signed, timestamp, signature, key, None).unwrap_or(Explanation::Unknown);
            let shown = match signed {
                Signed::Symmetric { request, .. } => Signed::Symmetric {
                    request,
                    access_token: "[hidden]",
                },
                other => other,
            };
            wrong_signature(service, found, &shown, timestamp)
        }
    })?;
    if hmac && !token.is_some_and(|t| core.token_is_live(t)) {
        return Err(refuse(
            service,
            BAD_TOKEN,
            "the access token is unknown or has expired",
        ));
    }
    Ok(verified.body)
}

/// The headers every transaction call needs. Returns the partner and external ID.
fn required_headers<'a>(headers: &'a Headers) -> Result<(&'a str, &'a str), (Fail, String)> {
    let get = |name: &str, max: usize| -> Result<&'a str, (Fail, String)> {
        let value = headers
            .get(name)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| (MISSING, format!("{name} is missing")))?;
        let printable = value.bytes().all(|b| (b' '..=b'~').contains(&b));
        if value.len() > max || !printable {
            return Err((
                BAD_FORMAT,
                format!("{name} is too long or not printable ASCII"),
            ));
        }
        Ok(value)
    };
    if !get("Content-Type", 100)?
        .to_ascii_lowercase()
        .starts_with("application/json")
    {
        return Err((BAD_FORMAT, "Content-Type must be application/json".into()));
    }
    get("CHANNEL-ID", 5)?;
    Ok((get("X-PARTNER-ID", 36)?, get("X-EXTERNAL-ID", 36)?))
}

fn transaction(
    core: &mut Core,
    products: &mut Products,
    request: &Request,
    service: &'static str,
    run: crate::products::Run,
) -> Reply {
    let signed_body = match verify(core, service, request) {
        Ok(body) => body,
        Err(refusal) => return refusal,
    };
    let external_id = match required_headers(&request.headers) {
        Ok((partner, id)) => {
            if !core.use_external_id(partner, id) {
                return fail(service, Fail(409, 0));
            }
            id.to_string()
        }
        Err((failure, why)) => return refuse(service, failure, why),
    };
    if let Some(early) = take_error(core, service) {
        return early;
    }
    let Ok(body @ Value::Object(_)) = serde_json::from_slice(&signed_body) else {
        return fail(service, BAD_REQUEST);
    };
    let call = Call { body, external_id };
    let done = match products.run(run, core, &call) {
        Ok(success) => reply(service, success.status, 0, success.body),
        Err(failure) => return fail(service, failure),
    };
    after(core, service, done)
}

/// A forced error replaces the work.
fn take_error(core: &mut Core, service: &str) -> Option<Reply> {
    let Some(NextReply::Error { status, case }) = core.next_reply else {
        return None;
    };
    core.next_reply = None;
    Some(fail(service, Fail(status, case)))
}

/// A forced timeout or pending changes a successful reply.
fn after(core: &mut Core, service: &str, done: Reply) -> Reply {
    match core.next_reply.take() {
        Some(NextReply::Timeout { delay_ms }) => Reply {
            delay_ms,
            ..fail(service, Fail(504, 0))
        },
        Some(NextReply::Pending) => {
            let mut body = done.body;
            if let Some(status) = body.get_mut("latestTransactionStatus") {
                *status = "03".into();
                body.insert("transactionStatusDesc".into(), "pending".into());
            }
            reply(service, 202, 0, body)
        }
        _ => done,
    }
}
