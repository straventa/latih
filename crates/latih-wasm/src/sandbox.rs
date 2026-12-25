//! `Sandbox` for JavaScript.

use crate::{millis, parse, write, Error};
use latih_sandbox::{Config, DeliveryId, DeliveryResult, Headers, Limits, Request};
use serde_json::{json, Map, Value};
use wasm_bindgen::prelude::wasm_bindgen;

/// The limits for the hosted sandbox, to put in the config's `limits`.
#[wasm_bindgen(js_name = hostedLimits)]
pub fn hosted_limits() -> Result<String, Error> {
    write(&Limits::hosted())
}

/// `base` with the fields of the JSON object `changes` put in place.
fn changed(base: &Config, changes: Map<String, Value>) -> Result<Config, Error> {
    let mut config =
        serde_json::to_value(base).map_err(|_| Error::new("cannot read the config"))?;
    for (name, value) in changes {
        let Some(field) = config.get_mut(&name) else {
            return Err(Error(format!("the config has no field \"{name}\"")));
        };
        *field = value;
    }
    serde_json::from_value(config)
        .map_err(|_| Error::new("a config field has the wrong type or is incomplete"))
}

#[wasm_bindgen]
pub struct Sandbox(pub(crate) latih_sandbox::Sandbox);

#[wasm_bindgen]
impl Sandbox {
    /// The config is the JSON of Rust's `Config`. The client ID, the secret,
    /// the three keys and `seed` (32 numbers) are needed; the rest have
    /// defaults.
    #[wasm_bindgen(constructor)]
    pub fn new(config_json: &str) -> Result<Sandbox, Error> {
        let given: Map<String, Value> = parse("the config", config_json)?;
        // The other needed fields are refused when empty; a seed is not.
        if !given.contains_key("seed") {
            return Err(Error::new("the config needs a seed of 32 random bytes"));
        }
        let empty = String::new;
        let base = Config::new(empty(), empty(), empty(), empty(), empty(), [0; 32]);
        let config = changed(&base, given)?;
        latih_sandbox::Sandbox::new(config)
            .map(Sandbox)
            .map_err(Error::new)
    }

    /// Changes the fields given and keeps the state.
    #[wasm_bindgen(js_name = setConfig)]
    pub fn set_config(&mut self, changes_json: &str) -> Result<(), Error> {
        let changes = parse("the config", changes_json)?;
        let config = changed(self.0.config(), changes)?;
        self.0.set_config(config).map_err(Error::new)
    }

    /// A request from the app. `headers_json` is a list of `[name, value]`
    /// pairs. Returns `{status, headers, body, delay_ms}`; wait `delay_ms`
    /// before sending it.
    pub fn handle(
        &mut self,
        method: &str,
        path: &str,
        headers_json: &str,
        body: &[u8],
        now: f64,
    ) -> Result<String, Error> {
        let request = Request {
            method: method.into(),
            path: path.into(),
            headers: Headers(parse("the list of headers", headers_json)?),
            body: body.to_vec(),
        };
        let response = self.0.handle(&request, millis(now)?);
        write(&json!({
            "status": response.status,
            "headers": response.headers.0,
            "body": String::from_utf8_lossy(&response.body),
            "delay_ms": response.delay_ms,
        }))
    }

    /// Runs a `Command` and returns the `Outcome`.
    pub fn command(&mut self, command_json: &str, now: f64) -> Result<String, Error> {
        let command = parse("the command", command_json)?;
        let outcome = self.0.command(command, millis(now)?).map_err(Error::new)?;
        write(&outcome)
    }

    /// The requests to send now, as a list of
    /// `{id, method, url, headers, body, timeout_ms}`.
    #[wasm_bindgen(js_name = takeDue)]
    pub fn take_due(&mut self, now: f64) -> Result<String, Error> {
        let due: Vec<Value> = self
            .0
            .take_due(millis(now)?)
            .iter()
            .map(|d| {
                json!({
                    "id": d.id,
                    "method": d.method,
                    "url": d.url,
                    "headers": d.headers.0,
                    "body": String::from_utf8_lossy(&d.body),
                    "timeout_ms": d.timeout_ms,
                })
            })
            .collect();
        write(&due)
    }

    /// The app answered delivery `id`.
    pub fn delivered(&mut self, id: f64, status: u16, body: &[u8], now: f64) -> Result<(), Error> {
        let result = DeliveryResult::Answer {
            status,
            body: body.to_vec(),
        };
        self.0
            .delivered(DeliveryId(id as u64), result, millis(now)?);
        Ok(())
    }

    /// Delivery `id` got no answer.
    pub fn failed(&mut self, id: f64, why: &str, now: f64) -> Result<(), Error> {
        let result = DeliveryResult::Failed(why.into());
        self.0
            .delivered(DeliveryId(id as u64), result, millis(now)?);
        Ok(())
    }

    /// When to call `takeDue` next.
    #[wasm_bindgen(js_name = nextDue)]
    pub fn next_due(&self) -> Option<f64> {
        self.0.next_due().map(|at| at as f64)
    }

    pub fn view(&self, now: f64) -> Result<String, Error> {
        write(&self.0.view(millis(now)?))
    }

    /// The whole state. It holds the keys, so store it like a secret.
    pub fn save(&self) -> Result<String, Error> {
        write(&self.0)
    }

    /// The sandbox that `save` wrote.
    pub fn load(saved: &str) -> Result<Sandbox, Error> {
        parse("the saved state", saved).map(Sandbox)
    }
}
