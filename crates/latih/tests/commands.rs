//! `latih init` and `latih explain`.

mod common;

use common::*;
use latih_core::{sign_hmac, Request, Signed};

#[test]
fn init_keeps_its_files_private_and_never_overwrites() {
    let dir = folder("init");
    let done = latih(&dir, &["init"], &[]);
    assert_eq!(done.code, 0, "{}", done.err);
    assert!(done.out.contains("TEST - NOT A PAYMENT"));
    let secret = std::fs::read_to_string(dir.join(".latih/client_secret")).unwrap();
    assert!(!done.out.contains(secret.trim()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &str| {
            let meta = std::fs::metadata(dir.join(path)).unwrap();
            meta.permissions().mode() & 0o777
        };
        assert_eq!(mode(".latih"), 0o700);
        for file in [
            "client_secret",
            "seed",
            "app_private.pem",
            "provider_private.pem",
        ] {
            assert_eq!(mode(&format!(".latih/{file}")), 0o600, "{file}");
        }
    }
    let again = latih(&dir, &["init"], &[]);
    assert_eq!(again.code, 2);
    let after = std::fs::read_to_string(dir.join(".latih/client_secret")).unwrap();
    assert_eq!(secret, after);
}

#[test]
fn explain_names_the_mistake_and_hides_what_is_secret() {
    let dir = folder("explain");
    let secret = "explain-test-secret";
    let token = "explain-test-token";
    let path = "/v1.0/qr/qr-mpm-query";
    let body = "{\n  \"originalReferenceNo\": \"1\"\n}";
    let time = "2026-01-15T10:00:00+07:00";
    let signed = Signed::Symmetric {
        request: Request {
            method: "POST",
            path,
            body: body.as_bytes(),
        },
        access_token: token,
    };
    let right = sign_hmac(secret, &signed.string_to_sign(time).unwrap()).unwrap();
    let request = |signature: &str| {
        let text = format!(
            "POST {path} HTTP/1.1\r\nX-TIMESTAMP: {time}\r\nX-SIGNATURE: {signature}\r\n\
             Authorization: Bearer {token}\r\n\r\n{body}"
        );
        std::fs::write(dir.join("request.txt"), text).unwrap();
        latih(
            &dir,
            &[
                "explain",
                "--request",
                "request.txt",
                "--secret-env",
                "SECRET",
            ],
            &[("SECRET", secret)],
        )
    };
    let good = request(&right);
    assert_eq!(good.code, 0, "{}{}", good.out, good.err);

    let bearer = Signed::Symmetric {
        request: Request {
            method: "POST",
            path,
            body: body.as_bytes(),
        },
        access_token: &format!("Bearer {token}"),
    };
    let wrong = sign_hmac(secret, &bearer.string_to_sign(time).unwrap()).unwrap();
    let bad = request(&wrong);
    assert_eq!(bad.code, 1);
    assert!(bad.out.contains("Bearer"), "{}", bad.out);
    assert!(bad.out.contains("[hidden]"), "{}", bad.out);
    for output in [&good.out, &good.err, &bad.out, &bad.err] {
        assert!(!output.contains(secret) && !output.contains(token));
    }

    let flag = latih(&dir, &["explain", "--secret", secret], &[]);
    assert_eq!(flag.code, 2);
}
