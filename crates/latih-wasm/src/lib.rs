//! The signature library and the simulator for JavaScript. Values cross as
//! JSON text, request bodies as bytes, and errors as thrown `Error`s. Times are
//! milliseconds since 1970, as `Date.now()` gives them.

mod demo;
mod sandbox;
mod signature;

pub use crate::demo::DemoApp;
pub use crate::sandbox::{hosted_limits, Sandbox};
pub use crate::signature::{explain, string_to_sign};

use latih_sandbox::Millis;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fmt;
use wasm_bindgen::{JsError, JsValue};

/// Thrown to JavaScript as an `Error`. The message never quotes the input,
/// which may hold a key or secret.
#[derive(Debug)]
pub struct Error(String);

impl Error {
    fn new(message: impl ToString) -> Error {
        Error(message.to_string())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<Error> for JsValue {
    fn from(error: Error) -> JsValue {
        JsError::from(error).into()
    }
}

/// `what` names the input in the message.
fn parse<T: DeserializeOwned>(what: &str, json: &str) -> Result<T, Error> {
    serde_json::from_str(json).map_err(|e| {
        let (line, column) = (e.line(), e.column());
        Error(format!(
            "{what} is not the expected JSON (line {line}, column {column})"
        ))
    })
}

fn write(value: &impl Serialize) -> Result<String, Error> {
    serde_json::to_string(value).map_err(|_| Error::new("cannot write JSON"))
}

fn millis(now: f64) -> Result<Millis, Error> {
    // The largest whole number JavaScript holds exactly.
    if !(0.0..=9_007_199_254_740_991.0).contains(&now) {
        return Err(Error::new("the time must be milliseconds since 1970"));
    }
    Ok(now as Millis)
}
