//! What JavaScript sees, run without JavaScript.

use latih_wasm::{explain, hosted_limits, string_to_sign, DemoApp, Sandbox};
use serde_json::{json, Value};

const APP_PRIVATE: &str = include_str!("../../../spec/keys/rsa-private.pem");
const APP_PUBLIC: &str = include_str!("../../../spec/keys/rsa-public.pem");
const PROVIDER_PRIVATE: &str = include_str!("../../../spec/keys/rsa-next-private.pem");
const PROVIDER_PUBLIC: &str = include_str!("../../../spec/keys/rsa-next-public.pem");
const OTHER_PRIVATE: &str = include_str!("../../../spec/keys/rsa-other-private.pem");
const SECRET: &str = "test-client-secret-0123456789";
const NOW: f64 = 1_768_446_000_000.0;

fn config() -> Value {
    json!({
        "client_id": "latih-client",
        "client_secret": SECRET,
        "app_public_key": APP_PUBLIC,
        "provider_private_key": PROVIDER_PRIVATE,
        "other_private_key": OTHER_PRIVATE,
        "seed": vec![7; 32],
        "callback_base_url": "http://127.0.0.1:3000",
        "limits": serde_json::from_str::<Value>(&hosted_limits().unwrap()).unwrap(),
    })
}

fn of(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

#[test]
fn a_payment_from_end_to_end() {
    let mut sandbox = Sandbox::new(&config().to_string()).unwrap();
    let app_config = json!({
        "client_id": "latih-client",
        "client_secret": SECRET,
        "private_key": APP_PRIVATE,
        "provider_public_key": PROVIDER_PUBLIC,
        "callback_signing": "rsa",
    });
    let mut app = DemoApp::new(&app_config.to_string()).unwrap();
    let action = json!({ "type": "create_qris", "amount": "10000.00" }).to_string();
    let response = of(app.perform(&mut sandbox, &action, NOW).unwrap());
    let body = of(response["body"].as_str().unwrap().into());
    let pay = json!({ "type": "qris", "action": "pay", "reference_no": body["referenceNo"] });
    sandbox.command(&pay.to_string(), NOW).unwrap();

    let mut sandbox = Sandbox::load(&sandbox.save().unwrap()).unwrap();
    let due = of(sandbox.take_due(NOW).unwrap());
    let answer = of(app.answer(&due[0].to_string(), NOW).unwrap());
    let body = answer["body"].as_str().unwrap().as_bytes();
    let id = due[0]["id"].as_f64().unwrap();
    sandbox.delivered(id, 200, body, NOW).unwrap();

    let view = of(sandbox.view(NOW).unwrap());
    assert_eq!(view["callbacks"][0]["outcome"], "succeeded");
    assert_eq!(of(app.orders().unwrap())[0]["credits"], 1);
    assert_eq!(sandbox.next_due(), None);
}

#[test]
fn errors_do_not_quote_the_input() {
    let mut wrong_type = config();
    wrong_type["limits"] = SECRET.into();
    let mut unknown = config();
    unknown["callback_url"] = SECRET.into();
    let mut no_seed = config();
    no_seed.as_object_mut().unwrap().remove("seed");
    for text in [
        wrong_type.to_string(),
        unknown.to_string(),
        no_seed.to_string(),
        format!("\"{SECRET}\""),
    ] {
        let Err(error) = Sandbox::new(&text) else {
            panic!("accepted");
        };
        assert!(!error.to_string().contains(SECRET), "{error}");
    }
    let mut sandbox = Sandbox::new(&config().to_string()).unwrap();
    assert!(sandbox.view(f64::NAN).is_err());
    assert!(sandbox.set_config(r#"{"client_id":""}"#).is_err());
    sandbox
        .set_config(r#"{"callback_signing":"hmac"}"#)
        .unwrap();
}

#[test]
fn the_signature_checker() {
    let input = json!({
        "type": "symmetric", "method": "POST", "path": "/x", "access_token": "t",
        "timestamp": "2026-01-15T10:00:00+07:00", "signature": "AAAA", "key": SECRET,
    })
    .to_string();
    let string = string_to_sign(&input, b"{}").unwrap();
    assert!(string.starts_with("POST:/x:t:"), "{string}");
    let found = of(explain(&input, b"{}").unwrap());
    assert_eq!(found["valid"], false);
}
