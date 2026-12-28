//! `latih up` with an app of the developer's beside the built-in demo app.

mod common;

use common::*;
use serde_json::{json, Value};
use std::time::Instant;

#[test]
fn a_demo_order_is_paid_with_hmac_while_an_app_is_set() {
    let dir = folder("demo-hmac");
    init(&dir, &[]);
    let (_app, app_port) = app(&dir, free_port(), "hmac", "");
    let toml = std::fs::read_to_string(dir.join("latih.toml")).unwrap();
    let toml = toml
        .replace("127.0.0.1:3000", &format!("127.0.0.1:{app_port}"))
        .replace("# signing = \"rsa\"", "signing = \"hmac\"");
    std::fs::write(dir.join("latih.toml"), toml).unwrap();
    let (_latih, port) = up(&dir);

    let create = json!({ "type": "create_qris", "amount": "10000.00" });
    let (_, made) = post(port, "/_latih/demo", &create);
    let body: Value = serde_json::from_str(made["body"].as_str().unwrap()).unwrap();
    let pay = json!({ "type": "qris", "action": "pay", "reference_no": body["referenceNo"] });
    assert_eq!(post(port, "/_latih/command", &pay).0, 200);

    let start = Instant::now();
    let callback = loop {
        let callbacks = view(port)["callbacks"].clone();
        let mut found = callbacks.as_array().unwrap().iter();
        let done = found.find(|c| c["product"] == "qris" && c["outcome"] != "waiting");
        if let Some(callback) = done {
            break callback.clone();
        }
        assert!(start.elapsed() < LIMIT, "no callback: {callbacks}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert_eq!(callback["outcome"], "succeeded", "{callback}");
}

#[test]
fn a_restart_gives_no_reference_a_second_time() {
    let dir = folder("restart");
    init(&dir, &[]);
    let numbers = || {
        let (_latih, port) = up(&dir);
        let make = |request: Value| post(port, "/_latih/demo", &request).1["body"].clone();
        let qris = make(json!({ "type": "create_qris", "amount": "10000.00" }));
        let va = make(json!({ "type": "create_va", "amount": "10000.00" }));
        let qris: Value = serde_json::from_str(qris.as_str().unwrap()).unwrap();
        let va: Value = serde_json::from_str(va.as_str().unwrap()).unwrap();
        let account = va["virtualAccountData"]["virtualAccountNo"].clone();
        assert!(account.is_string(), "{va}");
        (qris["referenceNo"].clone(), account)
    };
    let (first, second) = (numbers(), numbers());
    assert_ne!(first.0, second.0);
    assert_ne!(first.1, second.1);
}
