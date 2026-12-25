//! Signatures are checked against OpenSSL, not only against this crate.

use latih_core::*;
use proptest::prelude::*;
use std::io::Write;
use std::process::{Command, Stdio};

const TS: &str = "2026-01-15T10:00:00+07:00";
const BODY: &[u8] = b"{\n  \"merchantName\": \"Kopi  \\\"A\\\" \\\\\",\n  \"n\": 1.0\n}";

fn openssl(args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new("openssl")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("these tests need openssl");
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "openssl {args:?} failed");
    out.stdout
}

/// A fresh key pair as PEM, so that no key is stored in the repository.
fn key_pair(bits: u32) -> (String, String) {
    let bits = format!("rsa_keygen_bits:{bits}");
    let private = openssl(&["genpkey", "-algorithm", "RSA", "-pkeyopt", &bits], b"");
    let public = openssl(&["pkey", "-pubout"], &private);
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (text(private), text(public))
}

fn request(path: &str) -> Request<'_> {
    Request {
        method: "POST",
        path,
        body: BODY,
    }
}

#[test]
fn strings_follow_the_standard() {
    let hash = body_hash(BODY).unwrap();
    let r = request("/v1.0/qr/qr-mpm-query");
    let string = |s: Signed| s.string_to_sign(TS).unwrap();
    assert_eq!(
        string(Signed::Token { client_id: "app" }),
        format!("app|{TS}")
    );
    assert_eq!(
        string(Signed::Symmetric {
            request: r,
            access_token: "tok"
        }),
        format!("POST:/v1.0/qr/qr-mpm-query:tok:{hash}:{TS}")
    );
    assert_eq!(
        string(Signed::Asymmetric { request: r }),
        format!("POST:/v1.0/qr/qr-mpm-query:{hash}:{TS}")
    );
}

#[test]
fn minify_keeps_strings_and_numbers() {
    let expected = br#"{"merchantName":"Kopi  \"A\" \\","n":1.0}"#;
    assert_eq!(minify(BODY).unwrap(), expected);
    assert_eq!(minify(b"{\"a"), Err(UnterminatedString));
}

#[test]
fn empty_body_is_hashed_as_an_empty_string() {
    let sha256_of_nothing = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert_eq!(body_hash(b"").unwrap(), sha256_of_nothing);
}

#[test]
fn rsa_agrees_with_openssl() {
    let (private, public) = key_pair(2048);
    let dir = std::env::temp_dir().join(format!("latih-core-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let key_file = dir.join("key.pem");
    std::fs::write(&key_file, &private).unwrap();
    let sign = ["dgst", "-sha256", "-sign", key_file.to_str().unwrap()];
    let raw = openssl(&sign, b"app|now");
    std::fs::remove_dir_all(&dir).unwrap();
    let theirs = String::from_utf8(openssl(&["base64", "-A"], &raw)).unwrap();

    assert_eq!(sign_rsa(&private, "app|now").unwrap(), theirs);
    assert!(verify_rsa(&public, "app|now", &theirs).unwrap());
    assert!(!verify_rsa(&public, "app|later", &theirs).unwrap());
    assert!(!verify_rsa(&public, "app|now", "not base64!").unwrap());
    assert_eq!(verify_rsa("nonsense", "x", &theirs), Err(KeyError::Public));
    assert_eq!(sign_rsa(&public, "x"), Err(KeyError::Private));
}

#[test]
fn hmac_agrees_with_openssl() {
    let raw = openssl(&["dgst", "-sha512", "-hmac", "secret", "-binary"], b"text");
    let theirs = String::from_utf8(openssl(&["base64", "-A"], &raw)).unwrap();
    assert_eq!(sign_hmac("secret", "text").unwrap(), theirs);
    assert!(verify_hmac("secret", "text", &theirs).unwrap());
    assert!(!verify_hmac("other", "text", &theirs).unwrap());
    assert!(!verify_hmac("secret", "text", "").unwrap());
}

#[test]
fn unsafe_keys_and_secrets_are_refused() {
    let (short, short_public) = key_pair(1024);
    let signature = sign_rsa(&short, "x").unwrap();
    let verified = verify_rsa(&short_public, "x", &signature);
    assert_eq!(verified, Err(KeyError::TooShort));

    for secret in ["", " \n"] {
        assert_eq!(sign_hmac(secret, "x"), Err(KeyError::BlankSecret));
        assert_eq!(verify_hmac(secret, "x", ""), Err(KeyError::BlankSecret));
    }
    let as_secret = verify_hmac(&short_public, "x", "");
    assert_eq!(as_secret, Err(KeyError::SecretIsPem));
}

#[test]
fn debug_output_hides_the_token_and_the_body() {
    let signed = Signed::Symmetric {
        request: request("/v1.0/x"),
        access_token: "tok-123",
    };
    let shown = format!("{signed:?}");
    assert!(shown.contains("/v1.0/x"));
    assert!(!shown.contains("tok-123") && !shown.contains("Kopi"));
}

#[test]
fn explains_each_known_mistake() {
    let hash = body_hash(BODY).unwrap();
    let raw_hash = openssl(&["dgst", "-sha256", "-r"], BODY);
    let raw_hash = std::str::from_utf8(&raw_hash[..64]).unwrap();
    let up = hash.to_uppercase();
    let path = "/v1.0/x?a=1";
    let token = Signed::Token { client_id: "app" };
    let symmetric = Signed::Symmetric {
        request: request(path),
        access_token: "tok",
    };
    let cases = [
        (token, format!("app\n{TS}"), Mistake::NewlineSeparator),
        (token, format!("app:{TS}"), Mistake::ColonSeparator),
        (token, format!("app{TS}"), Mistake::NoSeparator),
        (
            symmetric,
            format!("POST:{path}:tok:{raw_hash}:{TS}"),
            Mistake::BodyNotMinified,
        ),
        (
            symmetric,
            format!("POST:{path}:tok:{up}:{TS}"),
            Mistake::UppercaseHash,
        ),
        (
            symmetric,
            format!("post:{path}:tok:{hash}:{TS}"),
            Mistake::LowercaseMethod,
        ),
        (
            symmetric,
            format!("POST:/v1.0/x:tok:{hash}:{TS}"),
            Mistake::QueryMissing,
        ),
        (
            symmetric,
            format!("POST:{path}:Bearer tok:{hash}:{TS}"),
            Mistake::BearerInToken,
        ),
        (
            symmetric,
            format!("POST:{path}:{hash}:{TS}"),
            Mistake::TokenMissing,
        ),
    ];
    for (signed, wrong, mistake) in cases {
        let signature = sign_hmac("secret", &wrong).unwrap();
        let found = explain(&signed, TS, |s| {
            verify_hmac("secret", s, &signature).unwrap()
        });
        assert_eq!(found, Some(mistake));
    }
}

#[test]
fn a_wrong_secret_is_not_blamed_on_the_string() {
    let signed = Signed::Asymmetric {
        request: request("/v1.0/x"),
    };
    let signature = sign_hmac("other", &signed.string_to_sign(TS).unwrap()).unwrap();
    let found = explain(&signed, TS, |s| {
        verify_hmac("secret", s, &signature).unwrap()
    });
    assert_eq!(found, None);
}

proptest! {
    #[test]
    fn minify_never_changes_the_json_value(keys in prop::collection::vec(".*", 0..5), n: i64) {
        let value = serde_json::json!({ "keys": keys, "n": n });
        let pretty = serde_json::to_vec_pretty(&value).unwrap();
        let small = minify(&pretty).unwrap();
        prop_assert_eq!(&small, &serde_json::to_vec(&value).unwrap());
        prop_assert_eq!(minify(&small).unwrap(), small);
    }

    #[test]
    fn minify_never_panics(bytes: Vec<u8>) {
        let _ = minify(&bytes);
    }
}
