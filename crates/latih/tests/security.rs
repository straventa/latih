//! The local rules: who may talk to Latih, and where Latih may send.

mod common;

use common::*;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[test]
fn the_control_routes_refuse_other_pages() {
    let dir = folder("rules");
    init(&dir, &[]);
    let (_latih, port) = up(&dir);
    assert_eq!(view(port)["payments"], json!([]));

    for path in ["/_latih/view", "/_latih/keys", "/", "/v1.0/qr/qr-mpm-query"] {
        let wrong = [("Host", "attacker.example")];
        assert_eq!(http(port, "GET", path, &wrong, "").0, 403, "{path}");
    }
    let reset = r#"{"type":"reset"}"#;
    let json_type = ("Content-Type", "application/json");
    let foreign = [("Origin", "http://attacker.example"), json_type];
    let command =
        |headers: &[(&str, &str)]| http(port, "POST", "/_latih/command", headers, reset).0;
    assert_eq!(command(&foreign), 403);
    assert_eq!(command(&[("Origin", "null"), json_type]), 403);
    let form = [("Content-Type", "application/x-www-form-urlencoded")];
    assert_eq!(command(&form), 415);
    assert_eq!(command(&[("Content-Type", "text/plain")]), 415);
    let own = format!("http://127.0.0.1:{port}");
    assert_eq!(command(&[("Origin", &own), json_type]), 200);

    // The page itself, with no other site allowed to frame it, and no CORS.
    let (status, page) = http(port, "GET", "/pay/abc", &[], "");
    assert_eq!(status, 200);
    assert!(!page.is_empty());
    let options = [("Origin", "http://attacker.example")];
    assert_eq!(
        http(port, "OPTIONS", "/_latih/command", &options, "").0,
        403
    );
}

#[test]
fn an_address_for_others_needs_a_token() {
    let dir = folder("bind");
    init(&dir, &[]);
    for token in ["", "short"] {
        let done = latih(
            &dir,
            &["up", "--bind", "0.0.0.0"],
            &[("LATIH_TOKEN", token)],
        );
        assert_eq!(done.code, 2);
        assert!(done.err.contains("LATIH_TOKEN"), "{}", done.err);
    }
}

#[test]
fn a_public_address_for_others_needs_a_token() {
    let dir = folder("public-url");
    init(&dir, &[]);
    for url in [
        "http://x.example",
        "https://abc.tunnel.example/",
        "http://127.0.0.1@x.example",
    ] {
        let done = latih(
            &dir,
            &["up", "--port", "0", "--public-url", url],
            &[("LATIH_TOKEN", "")],
        );
        assert_eq!(done.code, 2, "{url}");
        assert!(done.err.contains("LATIH_TOKEN"), "{}", done.err);
    }
}

/// An app that makes orders and answers every callback with a redirect.
fn redirecting_app(to: u16) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buffer = [0; 8192];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let reply = if buffer[..read].starts_with(b"POST /latih/create") {
                let body = r#"{"partnerReferenceNo":"a","referenceNo":"b","amount":"1.00"}"#;
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            } else {
                format!(
                    "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:{to}/x\r\n\
                     Content-Length: 0\r\n\r\n"
                )
            };
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    port
}

#[test]
fn a_redirect_is_not_followed() {
    let dir = folder("redirect");
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    let followed = Arc::new(AtomicBool::new(false));
    let seen = followed.clone();
    let target_port = target.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for _ in target.incoming() {
            seen.store(true, Ordering::SeqCst);
        }
    });
    let app = redirecting_app(target_port);
    let app_url = format!("app_url = \"http://127.0.0.1:{app}\"");
    let port = format!("port = {}", free_port());
    init(&dir, &[("app_url", &app_url), ("port", &port)]);
    let done = latih(&dir, &["check"], &[]);
    assert_eq!(done.code, 1, "{}", done.out);
    assert!(done.out.contains("HTTP 307"), "{}", done.out);
    assert!(!followed.load(Ordering::SeqCst));
}

#[test]
fn a_metadata_address_is_never_called() {
    let dir = folder("metadata");
    let port = format!("port = {}", free_port());
    let app_url = "app_url = \"http://169.254.169.254\"";
    init(&dir, &[("app_url", app_url), ("port", &port)]);
    let done = latih(&dir, &["check", "--allow-target", "169.254.169.254"], &[]);
    assert_eq!(done.code, 2);
    assert!(
        done.out.contains("an address Latih never calls"),
        "{}",
        done.out
    );
}

#[test]
fn another_computer_needs_allow_target() {
    let dir = folder("off-host");
    let port = format!("port = {}", free_port());
    let app_url = "app_url = \"http://203.0.113.7\"";
    init(&dir, &[("app_url", app_url), ("port", &port)]);
    let done = latih(&dir, &["check"], &[]);
    assert_eq!(done.code, 2);
    assert!(done.out.contains("--allow-target"), "{}", done.out);
}

#[test]
fn the_callback_address_and_signing_can_be_changed() {
    let dir = folder("target");
    init(&dir, &[]);
    let (_latih, port) = up(&dir);
    let keys = |port| {
        let (_, body) = http(port, "GET", "/_latih/keys", &[], "");
        serde_json::from_str::<serde_json::Value>(&body).unwrap()
    };
    for (url, why) in [
        ("https://127.0.0.1:3000", "only http"),
        ("127.0.0.1:3000", "plain http URL"),
        ("http://u@127.0.0.1:3000", "no user name"),
        ("http://127.0.0.1:3000/a?b=1", "no query"),
        ("http://169.254.169.254", "never calls"),
        ("http://203.0.113.7", "--allow-target 203.0.113.7"),
    ] {
        let (status, reply) = post(port, "/_latih/target", &json!({ "url": url }));
        assert_eq!(status, 400, "{url}");
        assert!(reply["error"].as_str().unwrap().contains(why), "{reply}");
    }
    let own = json!({ "url": "http://127.0.0.1:3999/snap" });
    assert_eq!(post(port, "/_latih/target", &own).0, 200);
    assert_eq!(keys(port)["callback_url"], own["url"]);
    assert_eq!(post(port, "/_latih/target", &json!({ "url": null })).0, 200);
    assert_eq!(keys(port)["callback_url"], "");

    let hmac = json!({ "signing": "hmac" });
    assert_eq!(post(port, "/_latih/signing", &hmac).0, 200);
    assert_eq!(keys(port)["callback_signing"], "hmac");
    assert_eq!(view(port)["callback_signing"], "hmac");
    let wrong = json!({ "signing": "md5" });
    assert_eq!(post(port, "/_latih/signing", &wrong).0, 400);
}
