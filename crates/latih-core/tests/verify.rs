//! Construction, `Debug` output and hostile input.

use latih_core::*;
use proptest::prelude::*;

const PUBLIC: &str = include_str!("../../../spec/keys/rsa-public.pem");
const PRIVATE: &str = include_str!("../../../spec/keys/rsa-private.pem");
/// RSA, 1024 bits.
const SHORT: &str = "-----BEGIN PUBLIC KEY-----
MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQCfPNbAeWiP6HZcv2YfYjqzICym
uu7WCEEueJSxmDrPNgbPTcFPu6FT+jRb01UuQKd8QU1Pn9T71IjtJ5W95RutfKqB
B9JlD63KMm2fs0dU9M7fJYv0tPIe5RWcjOIuwcL+B8WC3fEJiigQ0IyO9tw9aiu/
pM8/13S7GUrYW9tldwIDAQAB
-----END PUBLIC KEY-----
";

#[test]
fn unusable_keys_fail_at_construction() {
    let secrets = [
        ("", KeyError::BlankSecret),
        (" \n", KeyError::BlankSecret),
        (PUBLIC, KeyError::SecretIsPem),
    ];
    for (bad, error) in secrets {
        assert_eq!(Verifier::hmac(bad, None).unwrap_err(), error);
        assert_eq!(Verifier::hmac("secret", Some(bad)).unwrap_err(), error);
        let explained = explain(
            &Signed::Token { client_id: "app" },
            "now",
            "",
            Key::Secret(bad),
            None,
        );
        assert_eq!(explained, Err(error));
    }
    let keys = [
        ("", KeyError::Public),
        (PRIVATE, KeyError::Public),
        (SHORT, KeyError::TooShort),
    ];
    for (bad, error) in keys {
        assert_eq!(Verifier::rsa(bad, None).unwrap_err(), error);
        assert_eq!(Verifier::rsa(PUBLIC, Some(bad)).unwrap_err(), error);
        assert_eq!(TokenVerifier::new("app", bad, None).unwrap_err(), error);
        assert_eq!(
            TokenVerifier::new("app", PUBLIC, Some(bad)).unwrap_err(),
            error
        );
    }
}

#[test]
fn a_key_without_its_pem_lines_is_not_a_secret() {
    let bare = |pem: &str| -> String { pem.lines().filter(|l| !l.starts_with("-----")).collect() };
    let secrets = [
        bare(PUBLIC),
        bare(PRIVATE),
        bare(SHORT),
        format!("\"{}\"", bare(PUBLIC)),
        format!("\u{feff}{PUBLIC}"),
        format!("key: {PUBLIC}"),
    ];
    for bad in &secrets {
        let found = Verifier::hmac(bad, None).err();
        assert_eq!(found, Some(KeyError::SecretIsPem), "{bad}");
    }
}

const TS: &str = "2026-01-15T10:00:00+07:00";

/// A callback to `/v1.0/x` with a right HMAC signature over `tok-123`.
fn signed_callback<'a>(secret: &str, authorization: &'a str, body: &'a [u8]) -> Callback<'a> {
    let request = Request {
        method: "POST",
        path: "/v1.0/x",
        body,
    };
    let string = Signed::Symmetric {
        request,
        access_token: "tok-123",
    }
    .string_to_sign(TS)
    .unwrap();
    Callback {
        method: "POST",
        path: "/v1.0/x",
        timestamp: Some(TS),
        // Leaked, so that the callback can borrow it.
        signature: Some(sign_hmac(secret, &string).unwrap().leak()),
        authorization: Some(authorization),
        body,
    }
}

#[test]
fn the_access_token_is_the_one_that_was_signed() {
    let verifier = Verifier::hmac("secret", None).unwrap();
    let spaced = signed_callback("secret", "bearer   tok-123 ", b"{}");
    let verified = verifier.verify(&spaced).unwrap();
    assert_eq!(verified.access_token.as_deref(), Some("tok-123"));

    let request = Request {
        method: "POST",
        path: "/v1.0/x",
        body: b"{}",
    };
    let string = Signed::Asymmetric { request }.string_to_sign(TS).unwrap();
    let signature = sign_rsa(PRIVATE, &string).unwrap();
    let callback = Callback {
        signature: Some(&signature),
        ..spaced
    };
    let verified = Verifier::rsa(PUBLIC, None).unwrap().verify(&callback);
    assert_eq!(verified.unwrap().access_token, None);
}

#[test]
fn debug_output_hides_tokens_bodies_and_secrets() {
    let callback = Callback {
        method: "POST",
        path: "/v1.0/x",
        timestamp: Some("now"),
        signature: Some("c2lnbmF0dXJl"),
        authorization: Some("Bearer tok-123"),
        body: b"Kopi",
    };
    let token_request = TokenRequest {
        client_id: "app",
        timestamp: Some("now"),
        signature: Some("c2lnbmF0dXJl"),
    };
    let verifier = Verifier::hmac("tok-secret", Some("tok-next")).unwrap();
    let verified = verifier
        .verify(&signed_callback("tok-secret", "Bearer tok-123", b"Kopi"))
        .unwrap();
    assert_eq!(verified.access_token.as_deref(), Some("tok-123"));
    let shown = format!(
        "{callback:?} {token_request:?} {verified:?} {verifier:?} {:?}",
        Key::Secret("tok-secret")
    );
    for hidden in ["tok-", "Kopi", "75, 111", "c2ln"] {
        assert!(!shown.contains(hidden), "{shown}");
    }
}

/// Text that often gets past the first checks.
fn header() -> impl Strategy<Value = Option<String>> {
    prop_oneof![
        Just(None),
        ".*".prop_map(Some),
        "(Bearer )?[A-Za-z0-9+/]{0,400}={0,2}".prop_map(Some),
        "2026-01-15T10:00:00.{0,8}".prop_map(Some),
        Just(Some("2026-01-15T10:00:00+07:00".into())),
    ]
}

proptest! {
    #[test]
    fn hostile_input_never_panics(
        method in ".*",
        path in ".*",
        timestamp in header(),
        signature in header(),
        authorization in header(),
        body: Vec<u8>,
        now: i64,
    ) {
        let callback = Callback {
            method: &method,
            path: &path,
            timestamp: timestamp.as_deref(),
            signature: signature.as_deref(),
            authorization: authorization.as_deref(),
            body: &body,
        };
        prop_assert!(Verifier::hmac("secret", None).unwrap().verify(&callback).is_err());
        prop_assert!(Verifier::rsa(PUBLIC, None).unwrap().verify(&callback).is_err());
        let request = TokenRequest {
            client_id: &path,
            timestamp: timestamp.as_deref(),
            signature: signature.as_deref(),
        };
        let tokens = TokenVerifier::new(&path, PUBLIC, None).unwrap();
        prop_assert!(tokens.verify_token_request(&request, now).is_err());
        let signed = Signed::Symmetric {
            request: Request { method: &method, path: &path, body: &body },
            access_token: &method,
        };
        let text = signature.as_deref().unwrap_or_default();
        for key in [Key::Secret("secret"), Key::RsaPublic(PUBLIC)] {
            let found = explain(&signed, &method, text, key, authorization.as_deref());
            prop_assert!(found != Ok(Explanation::Valid));
        }
    }
}

/// These messages reach the developer, in replies and in `latih explain`.
#[test]
fn every_error_and_finding_has_its_own_message() {
    use std::collections::BTreeSet;
    let mistakes = [
        Mistake::NewlineSeparator,
        Mistake::ColonSeparator,
        Mistake::NoSeparator,
        Mistake::BodyNotMinified,
        Mistake::UppercaseHash,
        Mistake::LowercaseMethod,
        Mistake::QueryMissing,
        Mistake::BearerInToken,
        Mistake::TokenMissing,
        Mistake::EscapedSlashes,
        Mistake::PathPrefix,
        Mistake::FullUrl,
    ];
    let mut messages: Vec<String> = mistakes
        .map(|m| Explanation::Mistake(m).to_string())
        .to_vec();
    messages.extend(
        [
            Explanation::Valid,
            Explanation::MalformedBody,
            Explanation::SignatureNotBase64,
            Explanation::SignatureIsHex,
            Explanation::Unknown,
        ]
        .map(|e| e.to_string()),
    );
    messages.extend(
        [
            VerifyError::MissingSignature,
            VerifyError::MissingTimestamp,
            VerifyError::MissingToken,
            VerifyError::WrongClientId,
            VerifyError::MalformedTimestamp,
            VerifyError::StaleTimestamp,
            VerifyError::BadSignature,
        ]
        .map(|e| e.to_string()),
    );
    messages.extend(
        [
            KeyError::Private,
            KeyError::Public,
            KeyError::TooShort,
            KeyError::BlankSecret,
            KeyError::SecretIsPem,
        ]
        .map(|e| e.to_string()),
    );
    let distinct: BTreeSet<_> = messages.iter().filter(|m| !m.is_empty()).collect();
    assert_eq!(distinct.len(), messages.len(), "{messages:?}");
    assert!(!VerifyError::MalformedBody.to_string().is_empty());
    assert!(!UnterminatedString.to_string().is_empty());
}
