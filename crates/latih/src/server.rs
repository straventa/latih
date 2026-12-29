//! The HTTP side of the provider: SNAP routes, the control API under `/_latih`
//! and the web page, with the local security rules of `docs/design.md`.

use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use latih_sandbox::{Command, CommandError, DemoAction, DemoApp, Headers, Sandbox, Signing};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

const MAX_BODY: usize = 128 * 1024;
const NO_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Latih</title>
<h1>Latih is running</h1>
<p><strong>TEST - NOT A PAYMENT.</strong> No money moves.</p>
<p>This build has no web page. Run <code>scripts/build-web.sh</code> and build Latih again.</p>
<p>The control routes work without it: <a href=\"/_latih/view\">/_latih/view</a>.</p>";

pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Shared {
    pub sandbox: Mutex<Sandbox>,
    pub demo: Option<Mutex<DemoApp>>,
    /// The values of `GET /_latih/keys`, without the two that can change.
    pub keys: Value,
    /// The app's callback address, empty when the demo app answers.
    pub callback_url: Mutex<String>,
    /// The provider chosen at the start, in force while there is an address.
    pub provider: Option<String>,
    /// The `Host` values answered.
    pub hosts: Vec<String>,
    /// Needed by the control routes when others can reach them.
    pub token: Option<String>,
}

pub fn router(shared: Arc<Shared>) -> Router {
    Router::new().fallback(handle).with_state(shared)
}

fn error(status: StatusCode, message: &str) -> Response {
    json_reply(status, &json!({ "error": message }))
}

fn json_reply(status: StatusCode, value: &Value) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "application/json"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    (status, headers, value.to_string()).into_response()
}

/// Why a request is refused before anything reads it.
fn refused(shared: &Shared, headers: &HeaderMap, snap: bool) -> Option<&'static str> {
    let mut hosts = headers.get_all(header::HOST).iter();
    let (Some(host), None) = (hosts.next(), hosts.next()) else {
        return Some("one Host header is needed");
    };
    let host = host.to_str().unwrap_or_default();
    if !shared.hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        return Some("this Host is not Latih's own");
    }
    let own = format!("http://{host}");
    let foreign = headers.get_all(header::ORIGIN).iter().any(|origin| {
        let origin = origin.to_str().unwrap_or("null");
        // SNAP has a header of the same name that is no web origin (A25).
        let browser = origin.contains("://") || origin == "null";
        !origin.eq_ignore_ascii_case(&own) && (browser || !snap)
    });
    foreign.then_some("requests from another web page are refused")
}

async fn handle(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let path = request.uri().path().to_string();
    let snap = path.starts_with("/v1.0/");
    if let Some(why) = refused(&shared, request.headers(), snap) {
        return error(StatusCode::FORBIDDEN, why);
    }
    if let Some(route) = path.strip_prefix("/_latih/") {
        control(&shared, route, request).await
    } else if snap {
        provider(&shared, request).await
    } else if matches!(*request.method(), Method::GET | Method::HEAD) {
        page(&path)
    } else {
        error(StatusCode::NOT_FOUND, "there is no such route")
    }
}

async fn read(body: Body) -> Result<Vec<u8>, Response> {
    let read = tokio::time::timeout(Duration::from_secs(10), to_bytes(body, MAX_BODY)).await;
    match read {
        Ok(Ok(bytes)) => Ok(bytes.to_vec()),
        _ => Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "the body is too large or too slow",
        )),
    }
}

/// A SNAP call from the app.
async fn provider(shared: &Shared, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = match read(body).await {
        Ok(body) => body,
        Err(refusal) => return refusal,
    };
    let headers = parts.headers.iter().map(|(name, value)| {
        let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
        (name.as_str().to_string(), value)
    });
    let request = latih_sandbox::Request {
        method: parts.method.to_string(),
        path: parts
            .uri
            .path_and_query()
            .map_or("/", |p| p.as_str())
            .into(),
        headers: Headers(headers.collect()),
        body,
    };
    let response = lock(&shared.sandbox).handle(&request, now());
    tokio::time::sleep(Duration::from_millis(response.delay_ms)).await;
    let mut reply = Response::builder().status(response.status);
    for (name, value) in &response.headers.0 {
        reply = reply.header(name, value);
    }
    reply
        .body(Body::from(response.body))
        .unwrap_or_else(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "cannot reply"))
}

fn has_token(shared: &Shared, headers: &HeaderMap) -> bool {
    let Some(token) = &shared.token else {
        return true;
    };
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.as_bytes().strip_prefix(b"Bearer "))
        .unwrap_or_default();
    // Every byte is compared, so the time does not tell how much was right.
    given.len() == token.len()
        && given
            .iter()
            .zip(token.bytes())
            .fold(0, |d, (a, b)| d | (a ^ b))
            == 0
}

/// The JSON of a command, which another website's form cannot send.
async fn command_body<T: serde::de::DeserializeOwned>(request: Request) -> Result<T, Response> {
    let kind = request.headers().get(header::CONTENT_TYPE);
    let kind = kind.and_then(|v| v.to_str().ok()).unwrap_or_default();
    let kind = kind.split(';').next().unwrap_or_default().trim();
    if !kind.eq_ignore_ascii_case("application/json") {
        let status = StatusCode::UNSUPPORTED_MEDIA_TYPE;
        return Err(error(status, "Content-Type must be application/json"));
    }
    let body = read(request.into_body()).await?;
    serde_json::from_slice(&body)
        .map_err(|_| error(StatusCode::BAD_REQUEST, "the body is not the expected JSON"))
}

async fn control(shared: &Shared, route: &str, request: Request) -> Response {
    if !has_token(shared, request.headers()) {
        return error(StatusCode::UNAUTHORIZED, "the token is missing or wrong");
    }
    match (request.method().clone(), route) {
        (Method::GET, "view") => {
            let view = lock(&shared.sandbox).view(now());
            json_reply(StatusCode::OK, &json!(view))
        }
        (Method::GET, "keys") => json_reply(StatusCode::OK, &keys(shared)),
        (Method::POST, "signing") => match command_body::<SigningChoice>(request).await {
            Ok(choice) => signing(shared, choice.signing),
            Err(refusal) => refusal,
        },
        (Method::POST, "target") => match command_body::<Target>(request).await {
            Ok(target) => set_target(shared, target.url),
            Err(refusal) => refusal,
        },
        (Method::POST, "command") => match command_body::<Command>(request).await {
            Ok(command) => run(shared, command),
            Err(refusal) => refusal,
        },
        (Method::POST, "demo") => match command_body::<DemoAction>(request).await {
            Ok(action) => demo(shared, &action),
            Err(refusal) => refusal,
        },
        _ => error(StatusCode::NOT_FOUND, "there is no such route"),
    }
}

fn keys(shared: &Shared) -> Value {
    let mut keys = shared.keys.clone();
    keys["callback_url"] = json!(*lock(&shared.callback_url));
    keys["callback_signing"] = json!(lock(&shared.sandbox).config().callback_signing);
    keys
}

#[derive(serde::Deserialize)]
struct SigningChoice {
    signing: Signing,
}

/// Changes how callbacks are signed, for Latih and the demo app together.
fn signing(shared: &Shared, signing: Signing) -> Response {
    let mut sandbox = lock(&shared.sandbox);
    let mut config = sandbox.config().clone();
    config.callback_signing = signing;
    if let Err(why) = sandbox.set_config(config) {
        return error(StatusCode::BAD_REQUEST, &why.to_string());
    }
    if let Some(demo) = &shared.demo {
        lock(demo).set_signing(signing);
    }
    json_reply(StatusCode::OK, &json!({ "callback_signing": signing }))
}

#[derive(serde::Deserialize)]
struct Target {
    url: Option<String>,
}

/// Why callbacks may not go to `url`: the rules of `--allow-target` and of
/// what Latih can send.
fn target_refusal(sandbox: &Sandbox, url: &str) -> Option<String> {
    let plain = || Some("the address must be a plain http URL".to_string());
    let Ok(uri) = url.parse::<hyper::Uri>() else {
        return plain();
    };
    let (Some(scheme), Some(authority), Some(host)) =
        (uri.scheme_str(), uri.authority(), uri.host())
    else {
        return plain();
    };
    if scheme != "http" {
        return Some("only http addresses can be called".into());
    }
    if authority.as_str().contains('@') {
        return Some("the address must hold no user name".into());
    }
    if uri.query().is_some() {
        return Some("the callback address must have no query".into());
    }
    if crate::client::never_name(host) {
        return Some(format!("{host} is an address Latih never calls"));
    }
    if !sandbox.config().allows_target(url) {
        return Some(format!(
            "{host} is not on this computer; start Latih with --allow-target {host}"
        ));
    }
    None
}

/// Sets or, with `null`, removes the callback address.
fn set_target(shared: &Shared, url: Option<String>) -> Response {
    let mut sandbox = lock(&shared.sandbox);
    if let Some(why) = url.as_deref().and_then(|url| target_refusal(&sandbox, url)) {
        return error(StatusCode::BAD_REQUEST, &why);
    }
    let mut config = sandbox.config().clone();
    // The demo app, which answers without an address, gets no provider's shape.
    config.provider = url.as_ref().and(shared.provider.clone());
    config.callback_base_url = url.clone().or_else(|| Some(crate::up::DEMO_URL.into()));
    if let Err(why) = sandbox.set_config(config) {
        return error(StatusCode::BAD_REQUEST, &why.to_string());
    }
    *lock(&shared.callback_url) = url.clone().unwrap_or_default();
    json_reply(StatusCode::OK, &json!({ "url": url }))
}

fn run(shared: &Shared, command: Command) -> Response {
    let done = lock(&shared.sandbox).command(command, now());
    match done {
        Ok(outcome) => json_reply(StatusCode::OK, &json!(outcome)),
        Err(why) => {
            let status = match why {
                CommandError::NotFound => StatusCode::NOT_FOUND,
                CommandError::NotAllowed(_) => StatusCode::CONFLICT,
                CommandError::Invalid(_) => StatusCode::BAD_REQUEST,
            };
            error(status, &why.to_string())
        }
    }
}

/// Lets the demo app create or query something.
fn demo(shared: &Shared, action: &DemoAction) -> Response {
    let Some(demo) = &shared.demo else {
        let why = "the demo app needs the key pair Latih made; app_public_key is set";
        return error(StatusCode::CONFLICT, why);
    };
    let mut sandbox = lock(&shared.sandbox);
    let response = lock(demo).perform(&mut sandbox, action, now());
    let body = String::from_utf8_lossy(&response.body);
    json_reply(
        StatusCode::OK,
        &json!({ "status": response.status, "body": body }),
    )
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript",
        Some("css") => "text/css",
        Some("json") => "application/json",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// A file of the page. `/` is the page and `/pay/<reference>` the pay page.
fn page(path: &str) -> Response {
    let mut name = path.trim_start_matches('/');
    let pay = name
        .strip_prefix("pay/")
        .is_some_and(|r| !r.contains(['/', '.']));
    if name.is_empty() {
        name = "index.html";
    } else if pay {
        name = "pay.html";
    }
    let found = ASSETS.iter().find(|(n, _)| *n == name).map(|(_, b)| *b);
    let body = match found {
        Some(bytes) => bytes,
        None if name == "index.html" || pay => NO_PAGE.as_bytes(),
        None => return error(StatusCode::NOT_FOUND, "there is no such file"),
    };
    let headers = [
        (header::CONTENT_TYPE, content_type(name)),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // No other site may show the page in a frame and take clicks.
        (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'"),
    ];
    (headers, body).into_response()
}

#[cfg(test)]
mod tests {
    use super::content_type;

    /// A browser runs a script or a WebAssembly file only with its own type.
    #[test]
    fn each_file_of_the_page_has_its_type() {
        for (name, kind) in [
            ("a.html", "text/html; charset=utf-8"),
            ("a.js", "text/javascript"),
            ("a.mjs", "text/javascript"),
            ("a.css", "text/css"),
            ("a.json", "application/json"),
            ("a.wasm", "application/wasm"),
            ("a.svg", "image/svg+xml"),
            ("a.png", "image/png"),
            ("a.ico", "image/x-icon"),
            ("a.woff2", "font/woff2"),
            ("a", "application/octet-stream"),
        ] {
            assert_eq!(content_type(name), kind, "{name}");
        }
    }
}
