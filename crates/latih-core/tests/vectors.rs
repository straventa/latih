//! Runs every case in `spec/vectors.json`, and checks with OpenSSL that each
//! signature there is what its note says it is.

use latih_core::*;
use serde::Deserialize;
use std::io::Write;
use std::process::{Command, Stdio};

const KEYS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/keys");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Vectors {
    minify: Vec<Minify>,
    signatures: Vec<SignatureCase>,
    token_requests: Vec<TokenCase>,
    callbacks: Vec<CallbackCase>,
    explain: Vec<ExplainCase>,
    secrets: Vec<SecretCase>,
}

#[derive(Deserialize)]
struct SecretCase {
    name: String,
    note: String,
    secret: String,
    expect: String,
}

#[derive(Deserialize)]
struct Minify {
    name: String,
    note: String,
    body: String,
    minified: Option<String>,
    sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Kind {
    Token {
        client_id: String,
    },
    Symmetric {
        method: String,
        path: String,
        body: String,
        access_token: String,
    },
    Asymmetric {
        method: String,
        path: String,
        body: String,
    },
}

impl Kind {
    fn signed(&self) -> Signed<'_> {
        match self {
            Kind::Token { client_id } => Signed::Token { client_id },
            Kind::Symmetric {
                method,
                path,
                body,
                access_token,
            } => Signed::Symmetric {
                request: Request {
                    method,
                    path,
                    body: body.as_bytes(),
                },
                access_token,
            },
            Kind::Asymmetric { method, path, body } => Signed::Asymmetric {
                request: Request {
                    method,
                    path,
                    body: body.as_bytes(),
                },
            },
        }
    }
}

#[derive(Deserialize)]
struct SignatureCase {
    name: String,
    note: String,
    #[serde(flatten)]
    kind: Kind,
    timestamp: String,
    string_to_sign: String,
    signed_with: String,
    signed_string: String,
    signature: String,
    valid: bool,
}

#[derive(Deserialize)]
struct TokenCase {
    name: String,
    note: String,
    client_id: String,
    /// The one client accepted, if it is not `client_id`.
    expected_client_id: Option<String>,
    timestamp: Option<String>,
    now: i64,
    has_next: bool,
    signature: Option<String>,
    signed_with: Option<String>,
    signed_string: Option<String>,
    expect: String,
}

#[derive(Deserialize)]
struct CallbackCase {
    name: String,
    note: String,
    mode: String,
    has_next: bool,
    method: String,
    path: String,
    timestamp: Option<String>,
    authorization: Option<String>,
    body: String,
    signature: Option<String>,
    signed_with: Option<String>,
    signed_string: Option<String>,
    expect: String,
    matched_body: Option<String>,
}

#[derive(Deserialize)]
struct ExplainCase {
    name: String,
    note: String,
    #[serde(flatten)]
    kind: Kind,
    timestamp: String,
    key: String,
    base_url: Option<String>,
    signature: String,
    signed_with: Option<String>,
    signed_string: Option<String>,
    encoding: String,
    expect: String,
}

fn vectors() -> Vectors {
    serde_json::from_str(include_str!("../../../spec/vectors.json")).unwrap()
}

fn key_file(name: &str) -> String {
    std::fs::read_to_string(format!("{KEYS}/{name}")).unwrap()
}

fn public(name: &str) -> String {
    key_file(&format!("{name}-public.pem"))
}

fn secret(name: &str) -> String {
    key_file(&format!("{name}-secret.txt"))
}

/// The signature OpenSSL makes, with no help from this crate.
fn openssl_signature(signer: &str, string: &str, encoding: &str) -> String {
    let mut args = vec!["dgst".to_string()];
    if signer.starts_with("hmac") {
        args.extend(["-sha512", "-hmac", &secret(signer), "-binary"].map(String::from));
    } else {
        let key = format!("{KEYS}/{signer}-private.pem");
        args.extend(["-sha256", "-sign", &key].map(String::from));
    }
    let run = |args: &[String], input: &[u8]| {
        let mut child = Command::new("openssl")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("these tests need openssl");
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "openssl failed");
        out.stdout
    };
    let raw = run(&args, string.as_bytes());
    match encoding {
        "hex" => raw.iter().map(|b| format!("{b:02x}")).collect(),
        "base64" => String::from_utf8(run(&["base64".into(), "-A".into()], &raw)).unwrap(),
        other => panic!("unknown encoding {other}"),
    }
}

/// Every name is used once, and every note names its source.
#[test]
fn names_are_unique_and_notes_cite_a_source() {
    let v = vectors();
    let all: Vec<(&str, &str)> = (v.minify.iter().map(|c| (&*c.name, &*c.note)))
        .chain(v.signatures.iter().map(|c| (&*c.name, &*c.note)))
        .chain(v.token_requests.iter().map(|c| (&*c.name, &*c.note)))
        .chain(v.callbacks.iter().map(|c| (&*c.name, &*c.note)))
        .chain(v.explain.iter().map(|c| (&*c.name, &*c.note)))
        .chain(v.secrets.iter().map(|c| (&*c.name, &*c.note)))
        .collect();
    let mut names = std::collections::HashSet::new();
    for (name, note) in all {
        assert!(names.insert(name), "{name} is used twice");
        assert!(
            note.starts_with("SNAP v1.0.2 sections") || note.starts_with("assumption "),
            "{name}: {note}"
        );
    }
}

#[test]
fn minify_vectors() {
    for case in vectors().minify {
        let small = minify(case.body.as_bytes()).ok();
        let expected = case.minified.map(String::into_bytes);
        assert_eq!(small, expected, "{}", case.name);
        let hash = body_hash(case.body.as_bytes()).ok();
        assert_eq!(hash, case.sha256, "{}", case.name);
    }
}

#[test]
fn signature_vectors() {
    for case in vectors().signatures {
        let name = &case.name;
        let theirs = openssl_signature(&case.signed_with, &case.signed_string, "base64");
        assert_eq!(case.signature, theirs, "{name}");
        let string = case.kind.signed().string_to_sign(&case.timestamp).unwrap();
        assert_eq!(string, case.string_to_sign, "{name}");
        let (verified, ours) = if matches!(case.kind, Kind::Symmetric { .. }) {
            let key = secret("hmac");
            (
                verify_hmac(&key, &string, &case.signature),
                sign_hmac(&key, &string),
            )
        } else {
            (
                verify_rsa(&public("rsa"), &string, &case.signature),
                sign_rsa(&key_file("rsa-private.pem"), &string),
            )
        };
        assert_eq!(verified, Ok(case.valid), "{name}");
        assert_eq!(ours.unwrap() == case.signature, case.valid, "{name}");
    }
}

#[test]
fn token_request_vectors() {
    let next = public("rsa-next");
    for case in vectors().token_requests {
        let name = &case.name;
        if let (Some(signer), Some(string)) = (&case.signed_with, &case.signed_string) {
            let theirs = openssl_signature(signer, string, "base64");
            assert_eq!(case.signature, Some(theirs), "{name}");
        }
        let next = case.has_next.then_some(next.as_str());
        let expected = case.expected_client_id.as_ref();
        let expected = expected.unwrap_or(&case.client_id);
        let verifier = TokenVerifier::new(expected, &public("rsa"), next).unwrap();
        let request = TokenRequest {
            client_id: &case.client_id,
            timestamp: case.timestamp.as_deref(),
            signature: case.signature.as_deref(),
        };
        let found = match verifier.verify_token_request(&request, case.now) {
            Ok(slot) => format!("{slot:?}"),
            Err(error) => format!("{error:?}"),
        };
        assert_eq!(found, case.expect, "{name}");
    }
}

#[test]
fn callback_vectors() {
    for case in vectors().callbacks {
        let name = &case.name;
        if let (Some(signer), Some(string)) = (&case.signed_with, &case.signed_string) {
            let theirs = openssl_signature(signer, string, "base64");
            assert_eq!(case.signature, Some(theirs), "{name}");
        }
        let verifier = match case.mode.as_str() {
            "hmac" => {
                let next = secret("hmac-next");
                let next = case.has_next.then_some(next.as_str());
                Verifier::hmac(&secret("hmac"), next)
            }
            "rsa" => {
                let next = public("rsa-next");
                let next = case.has_next.then_some(next.as_str());
                Verifier::rsa(&public("rsa"), next)
            }
            other => panic!("unknown mode {other}"),
        }
        .unwrap();
        let result = verifier.verify(&Callback {
            method: &case.method,
            path: &case.path,
            timestamp: case.timestamp.as_deref(),
            signature: case.signature.as_deref(),
            authorization: case.authorization.as_deref(),
            body: case.body.as_bytes(),
        });
        let (found, body) = match result {
            Ok(verified) => (format!("{:?}", verified.key), Some(verified.body)),
            Err(error) => (format!("{error:?}"), None),
        };
        assert_eq!(found, case.expect, "{name}");
        assert_eq!(body, case.matched_body.map(String::into_bytes), "{name}");
    }
}

#[test]
fn secret_vectors() {
    for case in vectors().secrets {
        let found = match Verifier::hmac(&case.secret, None) {
            Ok(_) => "Ok".into(),
            Err(error) => format!("{error:?}"),
        };
        assert_eq!(found, case.expect, "{}", case.name);
    }
}

#[test]
fn explain_vectors() {
    let mut mistakes = std::collections::HashSet::new();
    for case in vectors().explain {
        let name = &case.name;
        if let (Some(signer), Some(string)) = (&case.signed_with, &case.signed_string) {
            let theirs = openssl_signature(signer, string, &case.encoding);
            assert_eq!(case.signature, theirs, "{name}");
        }
        let key_text = match case.key.as_str() {
            "hmac" => secret("hmac"),
            "rsa" => public("rsa"),
            other => panic!("unknown key {other}"),
        };
        let key = if case.key == "hmac" {
            Key::Secret(&key_text)
        } else {
            Key::RsaPublic(&key_text)
        };
        let found = explain(
            &case.kind.signed(),
            &case.timestamp,
            &case.signature,
            key,
            case.base_url.as_deref(),
        )
        .unwrap();
        let found = match found {
            Explanation::Mistake(mistake) => {
                mistakes.insert(format!("{mistake:?}"));
                format!("{mistake:?}")
            }
            other => format!("{other:?}"),
        };
        assert_eq!(found, case.expect, "{name}");
    }
    assert_eq!(mistakes.len(), 12, "a mistake has no vector");
}
