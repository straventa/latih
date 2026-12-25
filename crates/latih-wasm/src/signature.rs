//! `explain` and `stringToSign`, for the signature checker.

use crate::{parse, write, Error};
use latih_core::{Explanation, Key, Request, Signed};
use serde::Deserialize;
use serde_json::json;
use wasm_bindgen::prelude::wasm_bindgen;

/// What is signed: `type` is `token`, `symmetric` or `asymmetric`.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Parts {
    Token {
        client_id: String,
    },
    Symmetric {
        method: String,
        path: String,
        access_token: String,
    },
    Asymmetric {
        method: String,
        path: String,
    },
}

impl Parts {
    fn signed<'a>(&'a self, body: &'a [u8]) -> Signed<'a> {
        match self {
            Parts::Token { client_id } => Signed::Token { client_id },
            Parts::Symmetric {
                method,
                path,
                access_token,
            } => Signed::Symmetric {
                request: Request { method, path, body },
                access_token,
            },
            Parts::Asymmetric { method, path } => Signed::Asymmetric {
                request: Request { method, path, body },
            },
        }
    }
}

#[derive(Deserialize)]
struct Input {
    timestamp: String,
}

#[derive(Deserialize)]
struct Check {
    signature: String,
    /// The client secret for `symmetric`, else the signer's RSA public key.
    key: String,
    base_url: Option<String>,
}

/// The string to sign for `{type, timestamp, ...}`.
#[wasm_bindgen(js_name = stringToSign)]
pub fn string_to_sign(input_json: &str, body: &[u8]) -> Result<String, Error> {
    let parts: Parts = parse("the input", input_json)?;
    let input: Input = parse("the input", input_json)?;
    let signed = parts.signed(body);
    signed
        .string_to_sign(&input.timestamp)
        .map_err(|_| Error::new(Explanation::MalformedBody))
}

/// Checks `{type, timestamp, ..., signature, key, base_url}` and returns
/// `{valid, message, signed}`. `signed` is the string the sender signed when the
/// mistake is a known one, else `null`.
#[wasm_bindgen]
pub fn explain(input_json: &str, body: &[u8]) -> Result<String, Error> {
    let parts: Parts = parse("the input", input_json)?;
    let input: Input = parse("the input", input_json)?;
    let check: Check = parse("the input", input_json)?;
    let key = match parts {
        Parts::Symmetric { .. } => Key::Secret(&check.key),
        _ => Key::RsaPublic(&check.key),
    };
    let (found, signed) = latih_core::diagnose(
        &parts.signed(body),
        &input.timestamp,
        &check.signature,
        key,
        check.base_url.as_deref(),
    )
    .map_err(Error::new)?;
    write(&json!({
        "valid": found == Explanation::Valid,
        "message": found.to_string(),
        "signed": signed,
    }))
}
