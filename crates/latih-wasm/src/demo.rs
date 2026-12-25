//! `DemoApp` for JavaScript.

use crate::{millis, parse, write, Error, Sandbox};
use latih_sandbox::{Delivery, DeliveryId, DeliveryResult, Headers, Signing};
use serde::Deserialize;
use serde_json::json;
use wasm_bindgen::prelude::wasm_bindgen;

/// One entry of `Sandbox.takeDue`.
#[derive(Deserialize)]
struct Due {
    id: u64,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: String,
    timeout_ms: u64,
}

#[wasm_bindgen]
pub struct DemoApp(latih_sandbox::DemoApp);

#[wasm_bindgen]
impl DemoApp {
    /// The config is `{client_id, client_secret, private_key,
    /// provider_public_key, callback_signing}`, the last `"rsa"` or `"hmac"`.
    #[wasm_bindgen(constructor)]
    pub fn new(config_json: &str) -> Result<DemoApp, Error> {
        let config = parse("the demo app config", config_json)?;
        latih_sandbox::DemoApp::new(config)
            .map(DemoApp)
            .map_err(Error::new)
    }

    #[wasm_bindgen(js_name = setSigning)]
    pub fn set_signing(&mut self, signing: &str) -> Result<(), Error> {
        let signing = match signing {
            "rsa" => Signing::Rsa,
            "hmac" => Signing::Hmac,
            _ => return Err(Error::new("the signing must be \"rsa\" or \"hmac\"")),
        };
        self.0.set_signing(signing);
        Ok(())
    }

    /// Turns the app's bug on or off: it skips the signature check and credits
    /// every notice.
    #[wasm_bindgen(js_name = setBuggy)]
    pub fn set_buggy(&mut self, buggy: bool) {
        self.0.set_buggy(buggy);
    }

    /// Does a `DemoAction` against `sandbox`. Returns `{status, body}`.
    pub fn perform(
        &mut self,
        sandbox: &mut Sandbox,
        action_json: &str,
        now: f64,
    ) -> Result<String, Error> {
        let action = parse("the action", action_json)?;
        let response = self.0.perform(&mut sandbox.0, &action, millis(now)?);
        write(&json!({
            "status": response.status,
            "body": String::from_utf8_lossy(&response.body),
        }))
    }

    /// Answers one entry of `Sandbox.takeDue`. Returns `{status, body}` for
    /// `Sandbox.delivered`.
    pub fn answer(&mut self, delivery_json: &str, now: f64) -> Result<String, Error> {
        let due: Due = parse("the delivery", delivery_json)?;
        let delivery = Delivery {
            id: DeliveryId(due.id),
            method: due.method,
            url: due.url,
            headers: Headers(due.headers),
            body: due.body.into_bytes(),
            timeout_ms: due.timeout_ms,
        };
        match self.0.answer(&delivery, millis(now)?) {
            DeliveryResult::Answer { status, body } => write(&json!({
                "status": status,
                "body": String::from_utf8_lossy(&body),
            })),
            _ => Err(Error::new("the demo app gave no answer")),
        }
    }

    /// The orders the app made or was asked about, oldest first.
    pub fn orders(&self) -> Result<String, Error> {
        write(self.0.orders())
    }
}
