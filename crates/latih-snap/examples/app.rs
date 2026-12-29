//! An app that receives the QRIS and e-wallet callbacks of Latih, with
//! latih-snap and tiny_http, and has the test routes `latih check` needs.
//!
//! TEST CODE: the /latih routes make orders without a login, and the orders
//! live in memory.

use latih_snap::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::error::Error;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Failure = Box<dyn Error + Send + Sync>;

const MAX_BODY: u64 = 64 * 1024;

struct Order {
    product: String,
    /// The provider's reference.
    reference: String,
    amount: String,
    credits: u32,
}

/// A real app keeps these in its database.
#[derive(Default)]
struct Store {
    orders: HashMap<String, Order>,   // by partner reference
    issued: HashMap<String, Instant>, // tokens given to the provider, and when each ends
}

/// What the app needs to call the provider.
#[derive(Clone)]
struct Client {
    url: String,
    id: String,
    secret: String,
}

struct App {
    provider: Client,
    /// The developer chooses the mode. It is never read from the request.
    hmac: bool,
    callbacks: Verifier,
    token_requests: TokenVerifier, // the provider asking us for a token
    tokens: TokenCache,            // our token at the provider
    store: Mutex<Store>,
}

struct Answer {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
}

impl From<Reply> for Answer {
    fn from(reply: Reply) -> Self {
        Answer {
            status: reply.status,
            headers: reply.headers.into(),
            body: reply.body,
        }
    }
}

fn plain(status: u16, body: Value) -> Answer {
    Answer {
        status,
        headers: vec![("Content-Type", "application/json".into())],
        body: body.to_string(),
    }
}

/// A new numeric ID.
fn number() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!(
        "{millis}{:06}",
        NEXT.fetch_add(1, Ordering::Relaxed) % 1_000_000
    )
}

/// A token nobody can guess. The system's random numbers, without another
/// crate; this reads a Unix file.
fn random_token() -> Result<String, Failure> {
    let mut bytes = [0; 24];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// A POST over plain HTTP with the standard library, enough for Latih on this
/// computer. A real app uses its HTTP client, with TLS.
fn post(url: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<Value, Failure> {
    let limit = Duration::from_secs(5);
    let host = url
        .strip_prefix("http://")
        .ok_or("LATIH_URL must start with http://")?;
    let address = host.to_socket_addrs()?.next().ok_or("no address")?;
    let mut stream = TcpStream::connect_timeout(&address, limit)?;
    stream.set_read_timeout(Some(limit))?;
    stream.set_write_timeout(Some(limit))?;
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes())?;
    stream.write_all(body)?;
    let mut answer = String::new();
    stream.take(MAX_BODY).read_to_string(&mut answer)?;
    let (_, text) = answer.split_once("\r\n\r\n").ok_or("not an HTTP answer")?;
    Ok(serde_json::from_str(text)?)
}

fn fetch_token(provider: &Client, private_key: &str) -> Result<Token, Failure> {
    let headers = sign_token_request(&provider.id, private_key, SystemTime::now())?;
    let headers: Vec<_> = headers.iter().collect();
    let body = br#"{"grantType":"client_credentials"}"#;
    let answer = post(&provider.url, "/v1.0/access-token/b2b", &headers, body)?;
    let value = answer["accessToken"].as_str().ok_or("no accessToken")?;
    let seconds = answer["expiresIn"].as_str().ok_or("no expiresIn")?;
    Ok(Token {
        value: value.to_owned(),
        lifetime: Duration::from_secs(seconds.parse()?),
    })
}

impl App {
    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A signed call. A token the provider no longer knows is replaced once.
    fn call(&self, path: &str, value: &Value) -> Result<Value, Failure> {
        let body = value.to_string();
        let request = Request {
            method: "POST",
            path,
            body: body.as_bytes(),
        };
        let mut again = true;
        loop {
            let access_token = self.tokens.get_blocking()?;
            let key = SigningKey::Hmac {
                client_secret: &self.provider.secret,
                access_token: &access_token,
            };
            let signed = sign_transaction(&request, key, SystemTime::now())?;
            let external_id = number();
            let mut headers: Vec<_> = signed.iter().collect();
            headers.extend([
                ("X-PARTNER-ID", self.provider.id.as_str()),
                ("X-EXTERNAL-ID", &external_id),
                ("CHANNEL-ID", "95221"),
            ]);
            let answer = post(&self.provider.url, path, &headers, body.as_bytes())?;
            let code = answer["responseCode"].as_str().unwrap_or_default();
            // 401, any service, case 01: invalid token.
            if again && code.len() == 7 && code.starts_with("401") && code.ends_with("01") {
                self.tokens.forget(&access_token);
                again = false;
                continue;
            }
            if !code.starts_with('2') {
                return Err(format!("the provider answered {code}").into());
            }
            return Ok(answer);
        }
    }

    // The test-only routes.

    fn create(&self, question: &Value) -> Result<Value, Failure> {
        let product = question["product"].as_str().unwrap_or_default();
        let path = match product {
            "qris" => "/v1.0/qr/qr-mpm-generate",
            "ewallet" => "/v1.0/debit/payment-host-to-host",
            _ => return Err("this example has qris and ewallet only".into()),
        };
        let partner = format!("order-{}", number());
        let amount = "10000.00";
        let answer = self.call(
            path,
            &json!({
                "partnerReferenceNo": partner,
                "amount": { "value": amount, "currency": "IDR" },
                "merchantId": "EXAMPLE",
            }),
        )?;
        let reference = answer["referenceNo"].as_str().ok_or("no referenceNo")?;
        let order = Order {
            product: product.into(),
            reference: reference.into(),
            amount: amount.into(),
            credits: 0,
        };
        self.store().orders.insert(partner.clone(), order);
        Ok(json!({ "partnerReferenceNo": partner, "referenceNo": reference, "amount": amount }))
    }

    fn probe(&self, question: &Value) -> Result<Value, Failure> {
        let partner = question["partnerReferenceNo"].as_str().unwrap_or_default();
        let store = self.store();
        let order = store.orders.get(partner).ok_or("unknown order")?;
        Ok(json!({ "credits": order.credits }))
    }

    /// Asks the provider whether an order was paid.
    fn reconcile(&self, question: &Value) -> Result<Value, Failure> {
        let partner = question["partnerReferenceNo"].as_str().unwrap_or_default();
        let (path, service, reference) = {
            let store = self.store();
            let order = store.orders.get(partner).ok_or("unknown order")?;
            let (path, service) = match order.product.as_str() {
                "ewallet" => ("/v1.0/debit/status", "54"),
                _ => ("/v1.0/qr/qr-mpm-query", "47"),
            };
            (path, service, order.reference.clone())
        };
        let question = json!({ "originalReferenceNo": reference, "serviceCode": service });
        if self.call(path, &question)?["latestTransactionStatus"] == "00" {
            if let Some(order) = self.store().orders.get_mut(partner) {
                credit(order);
            }
        }
        Ok(json!({}))
    }

    // The callbacks.

    /// Verifies a QRIS or e-wallet notification, and credits its order.
    fn settle(&self, path: &str, headers: &[(&str, &[u8])], body: &[u8]) -> Result<(), Reason> {
        let header = |name| single_header(headers.iter().copied(), name);
        let verified = self.callbacks.verify(&Callback {
            method: "POST",
            path,
            timestamp: header("X-TIMESTAMP")?,
            signature: header("X-SIGNATURE")?,
            authorization: header("Authorization")?,
            body,
        })?;
        let mut store = self.store();
        // HMAC: the token is looked up after the signature.
        if let Some(token) = &verified.access_token {
            let ends = store.issued.get(token);
            if !ends.is_some_and(|ends| Instant::now() < *ends) {
                return Err(Reason::InvalidToken);
            }
        }
        // The bytes that were signed, not the ones received.
        let paid: Value =
            serde_json::from_slice(&verified.body).map_err(|_| Reason::MalformedBody)?;
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let order = store
            .orders
            .get_mut(&text(&paid["originalPartnerReferenceNo"]))
            .filter(|order| order.reference == text(&paid["originalReferenceNo"]))
            .ok_or(Reason::NotFound)?;
        if paid["latestTransactionStatus"] != "00" {
            return Ok(());
        }
        let amount = &paid["amount"];
        if amount["currency"] != "IDR" || amount["value"] != order.amount.as_str() {
            return Err(Reason::InvalidAmount);
        }
        // A repeat is a success that credits nothing.
        credit(order);
        Ok(())
    }

    /// The provider's request for a token, needed for HMAC callbacks only.
    fn give_token(&self, headers: &[(&str, &[u8])]) -> Result<Reply, Reason> {
        let header = |name| single_header(headers.iter().copied(), name);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Reason::Internal)?;
        let now = i64::try_from(now.as_secs()).map_err(|_| Reason::Internal)?;
        let request = TokenRequest {
            client_id: header("X-CLIENT-KEY")?.unwrap_or_default(),
            timestamp: header("X-TIMESTAMP")?,
            signature: header("X-SIGNATURE")?,
        };
        self.token_requests.verify_token_request(&request, now)?;
        let token = random_token().map_err(|_| Reason::Internal)?;
        let ends = Instant::now() + Duration::from_secs(900);
        self.store().issued.insert(token.clone(), ends);
        let fields = json!({ "accessToken": token, "tokenType": "Bearer", "expiresIn": "900" });
        let fields = fields.as_object().cloned().unwrap_or_default();
        Ok(ack_with("73", fields))
    }

    fn route(&self, method: &str, url: &str, headers: &[(&str, &[u8])], body: &[u8]) -> Answer {
        let path = url.split('?').next().unwrap_or_default();
        let service = match path {
            "/v1.0/qr/qr-mpm-notify" => "52",
            "/v1.0/debit/notify" => "56",
            _ => "",
        };
        if method != "POST" {
            return plain(404, json!({}));
        }
        if !service.is_empty() {
            return match self.settle(url, headers, body) {
                Ok(()) => ack(service).into(),
                Err(reason) => {
                    eprintln!("{path} refused: {reason}");
                    reject(service, reason).into()
                }
            };
        }
        if path == "/v1.0/access-token/b2b" {
            return match self.give_token(headers) {
                Ok(reply) => reply.into(),
                Err(reason) => reject("73", reason).into(),
            };
        }
        let run = match path {
            "/latih/create" => App::create,
            "/latih/probe" => App::probe,
            "/latih/reconcile" => App::reconcile,
            _ => return plain(404, json!({})),
        };
        let Ok(question) = serde_json::from_slice(body) else {
            return plain(400, json!({ "error": "bad JSON" }));
        };
        match run(self, &question) {
            Ok(answer) => plain(200, answer),
            Err(error) => {
                eprintln!("{path}: {error}");
                plain(500, json!({ "error": "failed" }))
            }
        }
    }

    fn serve(&self, mut request: tiny_http::Request) -> Result<(), Failure> {
        // The raw bytes, with a limit.
        let mut body = Vec::new();
        request
            .as_reader()
            .take(MAX_BODY + 1)
            .read_to_end(&mut body)?;
        let answer = if body.len() as u64 > MAX_BODY {
            plain(413, json!({}))
        } else {
            let headers: Vec<(&str, &[u8])> = request
                .headers()
                .iter()
                .map(|h| (h.field.as_str().as_str(), h.value.as_str().as_bytes()))
                .collect();
            let method = request.method().as_str();
            self.route(method, request.url(), &headers, &body)
        };
        let mut response =
            tiny_http::Response::from_string(answer.body).with_status_code(answer.status);
        for (name, value) in answer.headers {
            let header = tiny_http::Header::from_bytes(name, value)
                .map_err(|()| "a header that cannot be sent")?;
            response.add_header(header);
        }
        Ok(request.respond(response)?)
    }
}

/// Credits an order once. A real app does this in one database transaction, with
/// a unique key on the provider and originalReferenceNo.
fn credit(order: &mut Order) {
    order.credits = 1;
}

fn env(name: &str, fallback: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| fallback.into())
}

fn new_app() -> Result<App, Failure> {
    let dir = env("LATIH_DIR", ".latih");
    let read = |name: &str| -> Result<String, Failure> {
        let text = std::fs::read_to_string(format!("{dir}/{name}"))
            .map_err(|error| format!("{dir}/{name}: {error}"))?;
        Ok(text.trim().to_owned())
    };
    let provider = Client {
        url: env("LATIH_URL", "http://127.0.0.1:8520"),
        id: read("client_id")?,
        secret: read("client_secret")?,
    };
    let private_key = read("app_private.pem")?;
    let provider_key = read("provider_public.pem")?;
    let hmac = env("LATIH_SIGNING", "rsa") == "hmac";
    let callbacks = if hmac {
        Verifier::hmac(&provider.secret, None)?
    } else {
        Verifier::rsa(&provider_key, None)?
    };
    let token_requests = TokenVerifier::new(&provider.id, &provider_key, None)?;
    let caller = provider.clone();
    Ok(App {
        provider,
        hmac,
        callbacks,
        token_requests,
        tokens: TokenCache::new(move || fetch_token(&caller, &private_key)),
        store: Mutex::default(),
    })
}

fn main() -> Result<(), Failure> {
    let app = Arc::new(new_app()?);
    let port: u16 = env("PORT", "3000").parse()?;
    let server = tiny_http::Server::http(("127.0.0.1", port))?;
    let address = server.server_addr().to_ip().ok_or("not an IP address")?;
    let mode = if app.hmac { "HMAC" } else { "RSA" };
    eprintln!("{mode} callbacks, listening on {address}");
    for request in server.incoming_requests() {
        // Latih may ask for a token while it waits for another answer.
        let app = app.clone();
        std::thread::spawn(move || {
            if let Err(error) = app.serve(request) {
                eprintln!("{error}");
            }
        });
    }
    Ok(())
}

/// Callbacks with the fields and the kinds of value that provider documents
/// show. Every value here is made up.
#[cfg(test)]
mod tests {
    use super::*;

    const PRIVATE: &str = include_str!("../../../spec/keys/rsa-private.pem");
    const PUBLIC: &str = include_str!("../../../spec/keys/rsa-public.pem");
    const SECRET: &str = include_str!("../../../spec/keys/hmac-secret.txt");
    const QRIS: &str = "/v1.0/qr/qr-mpm-notify";
    const EWALLET: &str = "/v1.0/debit/notify";

    fn app(hmac: bool) -> App {
        let order = Order {
            product: "qris".into(),
            reference: "REF-1".into(),
            amount: "10002.00".into(),
            credits: 0,
        };
        let provider = Client {
            url: "http://127.0.0.1:1".into(),
            id: "test-client".into(),
            secret: SECRET.into(),
        };
        let callbacks = if hmac {
            Verifier::hmac(SECRET, None)
        } else {
            Verifier::rsa(PUBLIC, None)
        };
        App {
            provider,
            hmac,
            callbacks: callbacks.unwrap(),
            token_requests: TokenVerifier::new("test-client", PUBLIC, None).unwrap(),
            tokens: TokenCache::new(|| Err("not used".into())),
            store: Mutex::new(Store {
                orders: HashMap::from([("order-1".into(), order)]),
                issued: HashMap::new(),
            }),
        }
    }

    /// Sends a callback and gives the response code.
    fn send(app: &App, path: &str, key: SigningKey<'_>, body: &Value) -> String {
        let body = serde_json::to_vec_pretty(body).unwrap();
        let call = signed_callback(path, &body, key, SystemTime::now()).unwrap();
        let headers: Vec<(&str, &[u8])> = call
            .headers
            .iter()
            .map(|(name, value)| (name, value.as_bytes()))
            .collect();
        let answer = app.route("POST", path, &headers, &call.body);
        let answer: Value = serde_json::from_str(&answer.body).unwrap();
        answer["responseCode"].as_str().unwrap().to_owned()
    }

    fn rsa(app: &App, path: &str, body: &Value) -> String {
        let key = SigningKey::Rsa {
            private_key: PRIVATE,
        };
        send(app, path, key, body)
    }

    fn credits(app: &App) -> u32 {
        app.store().orders["order-1"].credits
    }

    /// A paid QRIS notice, with the fields of
    /// <https://docs.winpay.id/en/payments/snap-api/qris> and
    /// <https://docs.nicepay.co.id/nicepay-api-snap-notification-qris>.
    fn paid() -> Value {
        json!({
            "originalReferenceNo": "REF-1",
            "originalPartnerReferenceNo": "order-1",
            "latestTransactionStatus": "00",
            "transactionStatusDesc": "success",
            "amount": { "value": "10002.00", "currency": "IDR" },
            "externalStoreId": "STORE-1",
            "additionalInfo": {
                "channel": "QRIS",
                "rrn": "000000000001",
                "feeAmount": "70.01",
                "nettAmount": "9931.99",
            },
        })
    }

    #[test]
    fn a_paid_notice_credits_once() {
        let app = app(false);
        assert_eq!(rsa(&app, QRIS, &paid()), "2005200");
        assert_eq!(rsa(&app, QRIS, &paid()), "2005200");
        assert_eq!(credits(&app), 1);
    }

    /// Status 09 is shown by
    /// <https://docs.durianpay.id/docs/snap-qris-notify-callback-handling>.
    #[test]
    fn a_rejected_payment_is_answered_and_not_credited() {
        let app = app(false);
        let mut rejected = paid();
        rejected["latestTransactionStatus"] = "09".into();
        rejected["additionalInfo"] = json!({
            "rejectionReason": "made up",
            "failureReason": { "code": 1, "message": "made up" },
        });
        assert_eq!(rsa(&app, QRIS, &rejected), "2005200");
        assert_eq!(credits(&app), 0);
    }

    #[test]
    fn another_amount_or_order_is_refused() {
        let app = app(false);
        for (field, value, code) in [
            (
                "amount",
                json!({ "value": "1.00", "currency": "IDR" }),
                "4045213",
            ),
            (
                "amount",
                json!({ "value": "10002.00", "currency": "USD" }),
                "4045213",
            ),
            ("originalReferenceNo", json!("REF-2"), "4045201"),
            ("originalPartnerReferenceNo", json!("order-2"), "4045201"),
        ] {
            let mut body = paid();
            body[field] = value;
            assert_eq!(rsa(&app, QRIS, &body), code, "{field}");
        }
        assert_eq!(credits(&app), 0);
    }

    /// The fields of an e-wallet notice, as
    /// <https://developers.doku.com/get-started-with-doku-api/notification/http-notification-sample-for-snap.md>
    /// and <https://docs.midtrans.com/reference/payment-notification-api> list
    /// them. Midtrans marks `amount` optional: this app credits nothing then.
    #[test]
    fn an_ewallet_notice() {
        let app = app(false);
        let mut notice = json!({
            "originalReferenceNo": "REF-1",
            "originalPartnerReferenceNo": "order-1",
            "originalExternalId": "1",
            "latestTransactionStatus": "00",
            "transactionStatusDesc": "success",
            "additionalInfo": {},
        });
        assert_eq!(rsa(&app, EWALLET, &notice), "4045613");
        assert_eq!(credits(&app), 0);
        notice["amount"] = json!({ "value": "10002.00", "currency": "IDR" });
        assert_eq!(rsa(&app, EWALLET, &notice), "2005600");
        assert_eq!(credits(&app), 1);
    }

    #[test]
    fn an_hmac_callback_needs_a_token_we_issued() {
        let app = app(true);
        let key = SigningKey::Hmac {
            client_secret: SECRET,
            access_token: "issued-token",
        };
        assert_eq!(send(&app, QRIS, key, &paid()), "4015201");
        let past = Instant::now();
        app.store().issued.insert("issued-token".into(), past);
        assert_eq!(send(&app, QRIS, key, &paid()), "4015201");
        assert_eq!(credits(&app), 0);
        let later = Instant::now() + Duration::from_secs(900);
        app.store().issued.insert("issued-token".into(), later);
        assert_eq!(send(&app, QRIS, key, &paid()), "2005200");
        assert_eq!(credits(&app), 1);
    }
}
