//! The app's side of the sandbox, for every test file.
#![allow(dead_code)]

use latih_core::{sign_hmac, sign_rsa, Callback, Signed, Verified, Verifier, VerifyError};
use latih_sandbox::*;
use serde_json::{json, Value};

pub const APP_PRIVATE: &str = include_str!("../../../../spec/keys/rsa-private.pem");
pub const APP_PUBLIC: &str = include_str!("../../../../spec/keys/rsa-public.pem");
pub const PROVIDER_PRIVATE: &str = include_str!("../../../../spec/keys/rsa-next-private.pem");
pub const PROVIDER_PUBLIC: &str = include_str!("../../../../spec/keys/rsa-next-public.pem");
pub const OTHER_PRIVATE: &str = include_str!("../../../../spec/keys/rsa-other-private.pem");
pub const SECRET: &str = "test-client-secret-0123456789";
pub const CLIENT_ID: &str = "latih-client";
/// 2026-01-15T10:00:00+07:00
pub const NOW: Millis = 1_768_446_000_000;
pub const TIMESTAMP: &str = "2026-01-15T10:00:00+07:00";

pub fn config() -> Config {
    let mut config = Config::new(
        CLIENT_ID.into(),
        SECRET.into(),
        APP_PUBLIC.into(),
        PROVIDER_PRIVATE.into(),
        OTHER_PRIVATE.into(),
        [7; 32],
    );
    config.callback_base_url = Some("http://127.0.0.1:3000/api".into());
    config
}

pub struct App {
    pub sandbox: Sandbox,
    pub token: String,
    pub now: Millis,
    next_id: u64,
}

pub fn body_of(response: &Response) -> Value {
    serde_json::from_slice(&response.body).unwrap()
}

pub fn request(method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Request {
    let mut request = Request {
        method: method.into(),
        path: path.into(),
        body: body.to_vec(),
        ..Request::default()
    };
    for (name, value) in headers {
        request.headers.push(name, *value);
    }
    request
}

pub fn token_request(body: &str) -> Request {
    let string = Signed::Token {
        client_id: CLIENT_ID,
    }
    .string_to_sign(TIMESTAMP)
    .unwrap();
    let signature = sign_rsa(APP_PRIVATE, &string).unwrap();
    request(
        "POST",
        "/v1.0/access-token/b2b",
        &[
            ("Content-Type", "application/json"),
            ("X-TIMESTAMP", TIMESTAMP),
            ("X-CLIENT-KEY", CLIENT_ID),
            ("X-SIGNATURE", &signature),
        ],
        body.as_bytes(),
    )
}

impl App {
    pub fn new() -> App {
        App::with(config())
    }

    pub fn with(config: Config) -> App {
        let mut app = App {
            sandbox: Sandbox::new(config).unwrap(),
            token: String::new(),
            now: NOW,
            next_id: 0,
        };
        app.token = app.fetch_token();
        app
    }

    pub fn fetch_token(&mut self) -> String {
        let response = self.sandbox.handle(
            &token_request(r#"{"grantType":"client_credentials"}"#),
            self.now,
        );
        assert_eq!(response.status, 200, "{}", body_of(&response));
        body_of(&response)["accessToken"].as_str().unwrap().into()
    }

    /// A correctly signed HMAC request with a new `X-EXTERNAL-ID`.
    pub fn signed(&mut self, method: &str, path: &str, body: &[u8]) -> Request {
        self.next_id += 1;
        let id = self.next_id.to_string();
        let part = latih_core::Request { method, path, body };
        let signature = Signed::Symmetric {
            request: part,
            access_token: &self.token,
        }
        .string_to_sign(TIMESTAMP)
        .ok()
        .map(|s| sign_hmac(SECRET, &s).unwrap())
        .unwrap_or_else(|| "AAAA".into());
        let bearer = format!("Bearer {}", self.token);
        request(
            method,
            path,
            &[
                ("Content-Type", "application/json"),
                ("Authorization", &bearer),
                ("X-TIMESTAMP", TIMESTAMP),
                ("X-SIGNATURE", &signature),
                ("X-PARTNER-ID", CLIENT_ID),
                ("X-EXTERNAL-ID", &id),
                ("CHANNEL-ID", "95221"),
            ],
            body,
        )
    }

    pub fn send(&mut self, request: &Request) -> (u16, Value) {
        let response = self.sandbox.handle(request, self.now);
        (response.status, body_of(&response))
    }

    /// Posts `body` to `path`, signed. Returns the response code and the body.
    pub fn post(&mut self, path: &str, body: Value) -> (String, Value) {
        let request = self.signed("POST", path, body.to_string().as_bytes());
        let (status, body) = self.send(&request);
        let code = body["responseCode"].as_str().unwrap().to_string();
        assert!(code.starts_with(&status.to_string()), "{status} {code}");
        (code, body)
    }

    pub fn command(&mut self, command: Command) -> Result<Outcome, CommandError> {
        self.sandbox.command(command, self.now)
    }

    /// A command as the screen would send it.
    pub fn json_command(&mut self, command: Value) -> Result<Outcome, CommandError> {
        self.command(serde_json::from_value(command).unwrap())
    }

    pub fn due(&mut self) -> Vec<Delivery> {
        self.sandbox.take_due(self.now)
    }

    pub fn answer(&mut self, id: DeliveryId, status: u16, body: Value) {
        let body = body.to_string().into_bytes();
        let result = DeliveryResult::Answer { status, body };
        self.sandbox.delivered(id, result, self.now);
    }

    pub fn view(&self) -> View {
        self.sandbox.view(self.now)
    }
}

pub fn path_of(url: &str) -> &str {
    let rest = url.split_once("://").unwrap().1;
    &rest[rest.find('/').unwrap()..]
}

/// What the app's verifier says about a delivery.
pub fn verify(verifier: &Verifier, delivery: &Delivery) -> Result<Verified, VerifyError> {
    verifier.verify(&Callback {
        method: &delivery.method,
        path: path_of(&delivery.url),
        timestamp: delivery.headers.get("X-TIMESTAMP"),
        signature: delivery.headers.get("X-SIGNATURE"),
        authorization: delivery.headers.get("Authorization"),
        body: &delivery.body,
    })
}

pub fn json_of(delivery: &Delivery) -> Value {
    serde_json::from_slice(&delivery.body).unwrap()
}

pub fn money(value: &str) -> Value {
    json!({ "value": value, "currency": "IDR" })
}
