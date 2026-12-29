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
    assert_eq!(rows.len(), 15);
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
            15 - skipped.len(),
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
fn a_rebuilt_body_fails_raw_body_alone() {
    for signing in ["rsa", "hmac"] {
        let (dir, _app) = project(&format!("rebuild-{signing}"), signing, "rebuild-body");
        for product in PRODUCTS {
            let (code, rows) = check(&dir, product);
            assert_eq!(
                with_status(&rows, "fail"),
                ["raw-body"],
                "{signing} {product}: {rows:?}"
            );
            assert_eq!(code, 1);
        }
    }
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
    assert_eq!(with_status(&rows, "not_checked").len(), 14);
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
    let done = latih(&dir, &["check", "--product", "transfer"], &[]);
    let notice = bodies
        .recv_timeout(LIMIT)
        .unwrap_or_else(|_| panic!("no callback: {}{}", done.out, done.err));
    assert!(notice["beneficiaryAccountNo"].is_string(), "{notice}");
    assert!(notice["sourceAccountNo"].is_string(), "{notice}");
}

/// The row of `paid`, and everything `check` printed in any format.
fn paid(dir: &Path, args: &[&str]) -> (Value, String) {
    let run = |format: &str| {
        let mut all = vec!["check", "--format", format];
        all.extend(args);
        latih(dir, &all, &[])
    };
    let (json, text, junit) = (run("json"), run("text"), run("junit"));
    let report: Value = serde_json::from_str(&json.out)
        .unwrap_or_else(|_| panic!("no report: {}{}", json.out, json.err));
    let row = report["results"][0].clone();
    assert_eq!(row["scenario"], "paid");
    if let Some(url) = row["url"].as_str() {
        assert!(text.out.contains(url) && junit.out.contains(url), "{url}");
    }
    let printed = [json, text, junit].map(|d| d.out + &d.err).concat();
    (row, printed)
}

fn secret(dir: &Path, name: &str) -> String {
    let text = std::fs::read_to_string(dir.join(".latih").join(name)).unwrap();
    text.trim().to_string()
}

/// Runs the printed command as a shell would, from `dir`.
fn explain(dir: &Path, command: &str) -> (i32, String) {
    let bin = Path::new(env!("CARGO_BIN_EXE_latih")).parent().unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let done = std::process::Command::new("sh")
        .args(["-c", command])
        .current_dir(dir)
        .env("PATH", path)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&done.stdout).into_owned();
    (done.status.code().unwrap_or(-1), out)
}

/// An app that expects another way of signing answers 401 or 400.
fn wrong_signing(signing: &str) {
    let (dir, _app) = project(&format!("saved {signing}"), signing, "");
    let path = dir.join("latih.toml");
    let right = std::fs::read_to_string(&path).unwrap();
    let other = if signing == "rsa" { "hmac" } else { "rsa" };
    let wrong = right.replace(
        &format!("signing = \"{signing}\""),
        &format!("signing = \"{other}\""),
    );
    std::fs::write(&path, wrong).unwrap();
    // An older project may have no .gitignore.
    std::fs::remove_file(dir.join(".latih/.gitignore")).unwrap();
    let (row, printed) = paid(&dir, &[]);
    assert_eq!(row["status"], "fail", "{row}");
    assert!(row["url"]
        .as_str()
        .unwrap()
        .ends_with("/v1.0/qr/qr-mpm-notify"));
    let command = row["explain"].as_str().unwrap();
    assert!(
        printed.contains(&format!("see why: {command}")),
        "{printed}"
    );

    let saved = dir.join(".latih/paid_request.txt");
    let ignore = std::fs::read_to_string(dir.join(".latih/.gitignore")).unwrap();
    assert!(ignore.lines().any(|line| line == "*"), "{ignore}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&saved).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let (code, out) = explain(&dir, command);
    assert_eq!(code, 0, "{command}: {out}");
    assert!(out.contains("String to sign: POST"), "{out}");
    assert!(out.contains("the difference is in your app"), "{out}");

    // Also from another folder than the one of latih.toml.
    let other = folder(&format!("elsewhere-{signing}"));
    let config = format!("../saved {signing}/latih.toml");
    let done = latih(
        &other,
        &["check", "--config", &config, "--format", "json"],
        &[],
    );
    let report: Value = serde_json::from_str(&done.out).unwrap();
    let elsewhere = report["results"][0]["explain"].as_str().unwrap();
    let (code, more) = explain(&other, elsewhere);
    assert_eq!(code, 0, "{elsewhere}: {more}");

    let token = std::fs::read_to_string(&saved).unwrap();
    let token = token
        .lines()
        .find_map(|l| l.strip_prefix("Authorization: Bearer "));
    let mut secrets = vec![secret(&dir, "client_secret")];
    secrets.extend(token.map(str::to_string));
    for hidden in secrets {
        for text in [&printed, &out, &more] {
            assert!(!text.contains(&hidden), "{text}");
        }
    }

    std::fs::write(&path, right).unwrap();
    let (row, _) = paid(&dir, &[]);
    assert_eq!(row["status"], "pass", "{row}");
    assert!(!saved.exists());
}

#[test]
fn a_failed_paid_is_saved_and_explained_with_rsa() {
    wrong_signing("rsa");
}

#[test]
fn a_failed_paid_is_saved_and_explained_with_hmac() {
    wrong_signing("hmac");
}

#[test]
fn each_setup_mistake_gets_its_own_hint() {
    // The body parsed too early (400), another key (401), another path (404).
    let (dir, _app) = project("mistakes", "rsa", "");
    let path = dir.join("latih.toml");
    let right = std::fs::read_to_string(&path).unwrap();
    let app = right.split("app_url = \"").nth(1).unwrap();
    let app = app.split('"').next().unwrap().to_string();

    let lost = right.replace(
        "# [callback_urls]",
        &format!("[callback_urls]\n\"/v1.0/qr/qr-mpm-notify\" = \"{app}/nowhere?key=hush\""),
    );
    std::fs::write(&path, lost).unwrap();
    let (row, printed) = paid(&dir, &[]);
    assert_eq!(row["url"], format!("{app}/nowhere"));
    assert!(!printed.contains("hush"), "{printed}");
    let not_found = row["hint"].as_str().unwrap().to_string();
    assert!(not_found.contains("[callback_urls]"), "{not_found}");

    std::fs::write(&path, right).unwrap();
    let key = dir.join(".latih/provider_private.pem");
    std::fs::copy(dir.join(".latih/app_private.pem"), key).unwrap();
    let (row, _) = paid(&dir, &[]);
    let refused = row["hint"].as_str().unwrap();
    assert!(refused.contains("provider_public.pem"), "{row}");

    // Only a refusal that may be about the signature gets the command.
    let (parsed, explained) = answering(&dir, 400);
    assert!(parsed.contains("parsed before"), "{parsed}");
    assert!(explained);
    for (status, words) in [
        (404, "[callback_urls]"),
        (500, "log"),
        (200, "Credit the order before"),
    ] {
        let (hint, explained) = answering(&dir, status);
        assert!(hint.contains(words), "{status}: {hint}");
        assert!(!explained, "{status}");
        assert!(!dir.join(".latih/paid_request.txt").exists(), "{status}");
    }
    assert_ne!(not_found, refused);
    assert_ne!(refused, parsed);
    assert_ne!(parsed, not_found);
}

/// The hint of `paid` when the app answers every callback with this status,
/// and counts no credit, and whether `explain` is offered. What the app says is
/// not repeated.
fn answering(dir: &Path, status: u16) -> (String, bool) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buffer = [0; 8192];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]);
            let (status, body) = if request.starts_with("POST /latih/create") {
                let order = r#"{"partnerReferenceNo":"a","referenceNo":"b","amount":"1.00"}"#;
                (200, order)
            } else if request.starts_with("POST /latih/probe") {
                (200, r#"{"credits":0}"#)
            } else {
                (
                    status,
                    r#"{"responseCode":"2005200","private":"app-words"}"#,
                )
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let path = dir.join("latih.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let start = text.find("app_url").unwrap();
    let end = start + text[start..].find('\n').unwrap();
    let line = format!("app_url = \"http://127.0.0.1:{port}\"");
    let changed = format!("{}{line}{}", &text[..start], &text[end..]);
    std::fs::write(&path, changed).unwrap();
    let (row, printed) = paid(dir, &[]);
    assert!(!printed.contains("app-words"), "{printed}");
    let hint = row["hint"].as_str().unwrap().to_string();
    (hint, row.get("explain").is_some())
}

#[test]
fn what_explain_cannot_check_gets_no_command() {
    let (dir, _app) = project("no-command", "rsa", "");
    let (row, _) = paid(&dir, &["--provider", "nicepay"]);
    assert_eq!(row["status"], "fail", "{row}");
    assert!(row.get("explain").is_none(), "{row}");
    assert!(!dir.join(".latih/paid_request.txt").exists());

    let all = latih(&dir, &["check", "--provider", "all"], &[]);
    assert!(
        all.out.contains("run with --provider nicepay"),
        "{}",
        all.out
    );
    assert!(!all.out.contains("latih explain"), "{}", all.out);
}
