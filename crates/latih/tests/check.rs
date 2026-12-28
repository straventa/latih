//! `latih check` against the example app: the correct one and each broken one.

mod common;

use common::*;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::mpsc;

const PRODUCTS: [&str; 4] = ["qris", "va", "ewallet", "transfer"];

/// A folder set up for `check`, and the example app running in it.
fn project(name: &str, signing: &str, broken: &str) -> (std::path::PathBuf, Running) {
    let dir = folder(name);
    let latih_port = free_port();
    init(&dir, &[]);
    let (app, app_port) = app(&dir, latih_port, signing, broken);
    let toml = std::fs::read_to_string(dir.join("latih.toml")).unwrap();
    let toml = toml
        .replace("127.0.0.1:3000", &format!("127.0.0.1:{app_port}"))
        .replace("# reconcile_path", "reconcile_path")
        .replace("port = 8520", &format!("port = {latih_port}"))
        .replace("# signing = \"rsa\"", &format!("signing = \"{signing}\""));
    std::fs::write(dir.join("latih.toml"), toml).unwrap();
    (dir, app)
}

/// The exit code, and each scenario with its status.
fn check(dir: &Path, product: &str) -> (i32, Vec<(String, String)>) {
    let done = latih(
        dir,
        &["check", "--product", product, "--format", "json"],
        &[],
    );
    let report: Value = serde_json::from_str(&done.out)
        .unwrap_or_else(|_| panic!("no report: {}{}", done.out, done.err));
    assert_eq!(report["notice"], "TEST - NOT A PAYMENT");
    let rows = report["results"].as_array().unwrap();
    assert_eq!(rows.len(), 14);
    let rows = rows.iter().map(|row| {
        let text = |name: &str| row[name].as_str().unwrap().to_string();
        (text("scenario"), text("status"))
    });
    (done.code, rows.collect())
}

fn with_status(rows: &[(String, String)], status: &str) -> Vec<String> {
    let found = rows.iter().filter(|(_, s)| s == status);
    found.map(|(name, _)| name.clone()).collect()
}

fn good_app_passes(signing: &str) {
    let (dir, _app) = project(&format!("good-{signing}"), signing, "");
    for product in PRODUCTS {
        let (code, rows) = check(&dir, product);
        let mut skipped = Vec::new();
        if product == "va" {
            skipped.extend(["not-paid", "reordered"]);
        }
        if signing == "rsa" {
            skipped.push("forged-token");
        }
        assert_eq!(with_status(&rows, "skipped"), skipped, "{product}");
        assert_eq!(
            with_status(&rows, "pass").len(),
            14 - skipped.len(),
            "{product}: {rows:?}"
        );
        assert_eq!(code, 0, "{product}");
    }
}

#[test]
fn the_good_app_passes_every_scenario_with_rsa() {
    good_app_passes("rsa");
}

#[test]
fn the_good_app_passes_every_scenario_with_hmac() {
    good_app_passes("hmac");
}

fn fails_exactly(signing: &str, broken: &str, scenarios: &[&str]) {
    let (dir, _app) = project(&format!("{broken}-{signing}"), signing, broken);
    let (code, rows) = check(&dir, "qris");
    assert_eq!(with_status(&rows, "fail"), scenarios, "{broken}: {rows:?}");
    assert_eq!(code, 1);
}

#[test]
fn no_signature_check_fails_the_signature_scenarios() {
    let rsa = [
        "bad-signature",
        "missing-signature",
        "tampered-body",
        "wrong-path",
    ];
    fails_exactly("rsa", "no-signature-check", &rsa);
    let mut hmac = rsa.to_vec();
    hmac.push("forged-token");
    fails_exactly("hmac", "no-signature-check", &hmac);
}

#[test]
fn credit_twice_fails_the_repeats() {
    let repeats = [
        "duplicate-same-id",
        "duplicate-new-id",
        "concurrent",
        "late",
    ];
    fails_exactly("rsa", "credit-twice", &repeats);
}

#[test]
fn deduping_on_the_external_id_fails_a_new_id() {
    fails_exactly("rsa", "dedupe-external-id", &["duplicate-new-id", "late"]);
}

#[test]
fn ignoring_the_amount_fails_a_wrong_amount() {
    fails_exactly("rsa", "ignore-amount", &["wrong-amount"]);
}

#[test]
fn crediting_a_failed_status_fails_not_paid() {
    fails_exactly("rsa", "credit-failed", &["not-paid"]);
}

#[test]
fn crashing_on_bad_input_fails_a_missing_signature() {
    fails_exactly("rsa", "crash-bad-input", &["missing-signature"]);
}

#[test]
fn what_cannot_be_checked_is_never_a_pass() {
    let (dir, _app) = project("no-probe", "rsa", "");
    let toml = std::fs::read_to_string(dir.join("latih.toml")).unwrap();
    let toml = toml
        .replace("probe_path", "# probe_path")
        .replace("reconcile_path", "# reconcile_path");
    std::fs::write(dir.join("latih.toml"), toml).unwrap();
    let (code, rows) = check(&dir, "qris");
    assert!(with_status(&rows, "pass").is_empty(), "{rows:?}");
    assert_eq!(with_status(&rows, "not_checked").len(), 13);
    assert_eq!(code, 2);

    let text = latih(&dir, &["check"], &[]);
    assert!(text.out.contains("TEST - NOT A PAYMENT"));
    assert!(text.out.contains("no reconciliation route"));
    let junit = latih(&dir, &["check", "--format", "junit"], &[]);
    assert!(junit.out.starts_with("<?xml"));
    assert!(junit.out.contains("TEST - NOT A PAYMENT"));
}

#[test]
fn a_taken_port_is_said_clearly() {
    let dir = folder("port-taken");
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let line = format!("port = {port}");
    init(&dir, &[("port", &line)]);
    let done = latih(&dir, &["check"], &[]);
    assert_eq!(done.code, 2);
    assert!(done.err.contains("cannot listen on port"), "{}", done.err);
}

#[test]
fn late_without_a_reconciliation_route_is_not_checked() {
    let (dir, _app) = project("no-reconcile", "rsa", "");
    let toml = std::fs::read_to_string(dir.join("latih.toml")).unwrap();
    let toml = toml.replace("reconcile_path", "# reconcile_path");
    std::fs::write(dir.join("latih.toml"), toml).unwrap();
    let (code, rows) = check(&dir, "qris");
    assert_eq!(with_status(&rows, "not_checked"), ["late", "dropped"]);
    assert_eq!(code, 2);
}

/// An app that makes one order and keeps the bodies of the callbacks.
fn recording_app() -> (u16, mpsc::Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let (mut line, mut first, mut length) = (String::new(), String::new(), 0);
            while reader.read_line(&mut line).unwrap_or(0) > 2 {
                if first.is_empty() {
                    first = line.clone();
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                line.clear();
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let reply = if first.starts_with("POST /latih/create") {
                r#"{"partnerReferenceNo":"a","referenceNo":"b","amount":"1.00"}"#
            } else {
                if first.contains("/notify") {
                    let _ = send.send(serde_json::from_slice(&body).unwrap_or_default());
                }
                "{}"
            };
            let _ = write!(
                reader.get_mut(),
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (port, receive)
}

#[test]
fn a_transfer_notice_names_both_accounts_as_up_does() {
    let dir = folder("transfer-notice");
    let (app, bodies) = recording_app();
    let app_url = format!("app_url = \"http://127.0.0.1:{app}\"");
    let port = format!("port = {}", free_port());
    init(&dir, &[("app_url", &app_url), ("port", &port)]);
    latih(&dir, &["check", "--product", "transfer"], &[]);
    let notice = bodies.recv_timeout(LIMIT).expect("no callback");
    assert!(notice["beneficiaryAccountNo"].is_string(), "{notice}");
    assert!(notice["sourceAccountNo"].is_string(), "{notice}");
}
