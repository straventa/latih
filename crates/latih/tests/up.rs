//! `latih up` with an app of the developer's beside the built-in demo app.

mod common;

use common::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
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

#[test]
fn a_chosen_provider_is_said_to_be_unofficial() {
    let dir = folder("said");
    init(&dir, &[]);
    let child = Command::new(env!("CARGO_BIN_EXE_latih"))
        .args(["up", "--port", "0", "--provider", "doku"])
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut latih = Running(child);
    let stdout = latih.0.stdout.take().unwrap();
    let (send, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = send.send(line);
        }
    });
    loop {
        let line = lines
            .recv_timeout(LIMIT)
            .expect("the provider is not named");
        if line.starts_with("Unofficial doku callbacks for va, ewallet,") {
            break;
        }
    }
}

/// The demo app signs with the key Latih made, so it cannot stand for an app
/// with a key of its own.
#[test]
fn there_is_no_demo_app_with_the_apps_own_key() {
    let dir = folder("own-key");
    let line = "app_public_key = \".latih/app_public.pem\"";
    init(&dir, &[("app_public_key", line)]);
    let (_latih, port) = up(&dir);
    let create = json!({ "type": "create_qris", "amount": "10000.00" });
    assert_eq!(post(port, "/_latih/demo", &create).0, 409);
}
