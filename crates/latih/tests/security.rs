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

/// `up` as others would reach it: the control routes need the token.
#[test]
fn the_control_routes_need_the_whole_token() {
    let dir = folder("token");
    init(&dir, &[]);
    // 16 characters, the shortest that is taken.
    let token = "only-for-a-test!";
    let public = ["--public-url", "http://latih.example"];
    let (_latih, port) = up_public(&dir, public[1], token);
    let local = format!("127.0.0.1:{port}");
    let status = |authorization: Option<&str>| {
        let mut headers = vec![("Host", local.as_str())];
        if let Some(value) = authorization {
            headers.push(("Authorization", value));
        }
        http(port, "GET", "/_latih/keys", &headers, "").0
    };
    for wrong in [
        None,
        Some(""),
        Some("Bearer "),
        Some(token),
        Some("Bearer only-for-a-test"),
        Some("Bearer only-for-a-test!0"),
        Some("Bearer only-for-a-tesT!"),
        Some("Bearer pnly-for-a-test!"),
        // Two wrong bytes whose differences are the same.
        Some("Bearer noly-for-a-test!"),
        Some("Basic only-for-a-test!"),
    ] {
        assert_eq!(status(wrong), 401, "{wrong:?}");
    }
    assert_eq!(status(Some("Bearer only-for-a-test!")), 200);
    // The public address is Latih's own too.
    let named = [("Host", "latih.example")];
    assert_eq!(http(port, "GET", "/", &named, "").0, 200);

    for (token, why) in [("0123456789abcde", "short"), ("0123456789 abcdef", "space")] {
        let args = ["up", "--port", "0", public[0], public[1]];
        let done = latih(&dir, &args, &[("LATIH_TOKEN", token)]);
        assert_eq!(done.code, 2, "{why}");
    }
}

#[test]
fn an_address_of_this_computer_needs_no_token() {
    let dir = folder("local-url");
    init(&dir, &[]);
    for url in [
        "http://localhost:1",
        "http://LocalHost:1",
        "http://127.0.0.2:1",
        "http://[::1]:1",
    ] {
        let (_latih, port) = up_public(&dir, url, "");
        let host = [("Host", &*format!("127.0.0.1:{port}"))];
        let status = http(port, "GET", "/_latih/view", &host, "").0;
        assert_eq!(status, 200, "{url}");
    }
}

#[test]
fn only_snap_routes_take_the_snap_origin() {
    let dir = folder("origin");
    init(&dir, &[]);
    let (_latih, port) = up(&dir);
    let status = |path: &str, origin: &str| {
        let headers = [("Origin", origin), ("Content-Type", "application/json")];
        http(port, "POST", path, &headers, "{}").0
    };
    let token = "/v1.0/access-token/b2b";
    // The SNAP header of the same name reaches the provider, which answers it.
    assert_eq!(status(token, "www.shop.example"), 400);
    assert_eq!(status(token, "http://shop.example"), 403);
    assert_eq!(status(token, "null"), 403);
    assert_eq!(status("/_latih/command", "www.shop.example"), 403);
    let two = [("Host", "127.0.0.1"), ("Host", "127.0.0.1")];
    assert_eq!(http(port, "GET", "/", &two, "").0, 403);
}

#[test]
fn a_body_over_128_kib_is_not_read() {
    let dir = folder("large");
    init(&dir, &[]);
    let (_latih, port) = up(&dir);
    let status = |path: &str, length: usize| {
        let headers = [("Content-Type", "application/json")];
        http(port, "POST", path, &headers, &" ".repeat(length)).0
    };
    for path in ["/_latih/command", "/v1.0/access-token/b2b"] {
        assert_ne!(status(path, 128 * 1024), 413, "{path}");
        assert_eq!(status(path, 128 * 1024 + 1), 413, "{path}");
    }
}

#[test]
fn a_file_the_page_does_not_have_is_not_found() {
    let dir = folder("no-file");
    init(&dir, &[]);
    let (_latih, port) = up(&dir);
    for (path, status) in [("/", 200), ("/pay/abc", 200), ("/nothing.js", 404)] {
        assert_eq!(http(port, "GET", path, &[], "").0, status, "{path}");
    }
    assert_eq!(http(port, "POST", "/", &[], "").0, 404);
}
