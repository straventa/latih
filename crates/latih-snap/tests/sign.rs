//! Signing, checked against the verifiers and `spec/vectors.json`.

use latih_core::unix_seconds;
use latih_snap::*;
use serde_json::Value;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PRIVATE: &str = include_str!("../../../spec/keys/rsa-private.pem");
const PUBLIC: &str = include_str!("../../../spec/keys/rsa-public.pem");
const SECRET: &str = include_str!("../../../spec/keys/hmac-secret.txt");
const TOKEN: &str = "test-access-token";
const PATH: &str = "/v1.0/qr/qr-mpm-notify?x=1";
const BODY: &[u8] = br#"{ "originalReferenceNo": "REF-1" }"#;

const HMAC: SigningKey<'static> = SigningKey::Hmac {
    client_secret: SECRET,
    access_token: TOKEN,
};
const RSA: SigningKey<'static> = SigningKey::Rsa {
    private_key: PRIVATE,
};

fn at(seconds: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(u64::try_from(seconds).unwrap())
}

fn names(headers: &Headers) -> Vec<&str> {
    headers.iter().map(|(name, _)| name).collect()
}

fn verifier(key: SigningKey<'_>) -> Verifier {
    match key {
        SigningKey::Hmac { .. } => Verifier::hmac(SECRET, None),
        SigningKey::Rsa { .. } => Verifier::rsa(PUBLIC, None),
    }
    .unwrap()
}

#[test]
fn the_token_request_passes_the_token_verifier() {
    let now = at(1_768_446_000);
    let headers = sign_token_request("test-client", PRIVATE, now).unwrap();
    assert_eq!(
        names(&headers),
        ["Content-Type", "X-TIMESTAMP", "X-CLIENT-KEY", "X-SIGNATURE"]
    );
    assert_eq!(headers.get("x-client-key"), Some("test-client"));
    let request = TokenRequest {
        client_id: "test-client",
        timestamp: headers.get("X-TIMESTAMP"),
        signature: headers.get("X-SIGNATURE"),
    };
    let verifier = TokenVerifier::new("test-client", PUBLIC, None).unwrap();
    let slot = verifier.verify_token_request(&request, 1_768_446_000);
    assert_eq!(slot, Ok(KeySlot::Current));
}

#[test]
fn a_transaction_passes_the_verifier() {
    let request = Request {
        method: "POST",
        path: PATH,
        body: BODY,
    };
    let common = ["Content-Type", "X-TIMESTAMP", "X-SIGNATURE"];
    for (key, extra) in [(HMAC, Some("Authorization")), (RSA, None)] {
        let headers = sign_transaction(&request, key, at(1_768_446_000)).unwrap();
        let expected: Vec<_> = common.into_iter().chain(extra).collect();
        assert_eq!(names(&headers), expected);
        let verified = verifier(key).verify(&Callback {
            method: "POST",
            path: PATH,
            timestamp: headers.get("X-TIMESTAMP"),
            signature: headers.get("X-SIGNATURE"),
            authorization: headers.get("Authorization"),
            body: BODY,
        });
        assert!(verified.is_ok(), "{key:?}: {verified:?}");
    }
}

#[test]
fn signatures_equal_the_shared_vectors() {
    let vectors: Value = serde_json::from_str(include_str!("../../../spec/vectors.json")).unwrap();
    let mut kinds = Vec::new();
    for case in vectors["signatures"].as_array().unwrap() {
        let text = |name: &str| case[name].as_str().unwrap();
        let timestamp = text("timestamp");
        // The library writes Jakarta time without a fraction.
        if case["valid"] != true || !timestamp.ends_with("+07:00") || timestamp.contains('.') {
            continue;
        }
        let now = at(unix_seconds(timestamp).unwrap());
        let headers = if case["kind"] == "token" {
            sign_token_request(text("client_id"), PRIVATE, now)
        } else {
            let request = Request {
                method: text("method"),
                path: text("path"),
                body: text("body").as_bytes(),
            };
            let key = if case["kind"] == "symmetric" {
                SigningKey::Hmac {
                    client_secret: SECRET,
                    access_token: text("access_token"),
                }
            } else {
                RSA
            };
            sign_transaction(&request, key, now)
        }
        .unwrap();
        let name = text("name");
        assert_eq!(headers.get("X-TIMESTAMP"), Some(timestamp), "{name}");
        assert_eq!(
            headers.get("X-SIGNATURE"),
            Some(text("signature")),
            "{name}"
        );
        kinds.push(text("kind"));
    }
    for kind in ["token", "symmetric", "asymmetric"] {
        assert!(kinds.contains(&kind), "no {kind} vector was used");
    }
}

#[test]
fn what_cannot_be_signed() {
    let now = SystemTime::now();
    let sign = |key, body: &[u8]| {
        let request = Request {
            method: "POST",
            path: PATH,
            body,
        };
        sign_transaction(&request, key, now).unwrap_err()
    };
    let hmac = |client_secret, access_token| SigningKey::Hmac {
        client_secret,
        access_token,
    };
    assert_eq!(sign(hmac(SECRET, " "), BODY), SignError::NoAccessToken);
    assert_eq!(
        sign(hmac(" ", TOKEN), BODY),
        SignError::Key(KeyError::BlankSecret)
    );
    assert_eq!(
        sign(hmac(PUBLIC, TOKEN), BODY),
        SignError::Key(KeyError::SecretIsPem)
    );
    assert_eq!(sign(RSA, br#"{"a":"b"#), SignError::MalformedBody);
    let public = SigningKey::Rsa {
        private_key: PUBLIC,
    };
    assert_eq!(sign(public, BODY), SignError::Key(KeyError::Private));
    let short = sign_token_request("app", &short_key(), now).unwrap_err();
    assert_eq!(short, SignError::Key(KeyError::TooShort));
}

#[test]
fn a_signed_callback_passes_and_a_changed_one_does_not() {
    for key in [HMAC, RSA] {
        let call = signed_callback(PATH, BODY, key, SystemTime::now()).unwrap();
        let verifier = verifier(key);
        assert!(verifier.verify(&call.callback()).is_ok(), "{key:?}");
        assert_eq!(call.headers.get("X-PARTNER-ID"), Some("test-partner"));
        assert_eq!(call.headers.get("X-EXTERNAL-ID"), Some("1"));
        assert_eq!(call.headers.get("CHANNEL-ID"), Some("95221"));

        let mut body = call.clone();
        body.body[5] ^= 1;
        let mut path = call.clone();
        path.path.push('2');
        for changed in [body, path] {
            let found = verifier.verify(&changed.callback());
            assert_eq!(found, Err(VerifyError::BadSignature), "{key:?}");
        }
    }
}

#[test]
fn debug_holds_nothing_secret() {
    let call = signed_callback(PATH, BODY, HMAC, SystemTime::now()).unwrap();
    let token = Token {
        value: TOKEN.into(),
        lifetime: Duration::from_secs(900),
    };
    let cache = TokenCache::new(|| Err("unused".into()));
    let error = sign_token_request("app", PUBLIC, SystemTime::now()).unwrap_err();
    let shown = format!(
        "{HMAC:?} {RSA:?} {call:?} {:?} {token:?} {cache:?} {error:?} {:?}",
        call.headers,
        ack_with(
            "25",
            serde_json::json!({ "note": TOKEN })
                .as_object()
                .unwrap()
                .clone()
        ),
    );
    let signature = call.headers.get("X-SIGNATURE").unwrap();
    for hidden in [
        SECRET.trim(),
        TOKEN,
        signature,
        "REF-1",
        "-----BEGIN",
        "MIIE",
    ] {
        assert!(!shown.contains(hidden), "{hidden} in {shown}");
    }
}

/// RSA, 1024 bits, made for this run so that no key is kept in the file.
fn short_key() -> String {
    let args = [
        "genpkey",
        "-algorithm",
        "RSA",
        "-pkeyopt",
        "rsa_keygen_bits:1024",
    ];
    let out = Command::new("openssl")
        .args(args)
        .output()
        .expect("this test needs openssl");
    assert!(out.status.success(), "openssl failed");
    String::from_utf8(out.stdout).unwrap()
}
