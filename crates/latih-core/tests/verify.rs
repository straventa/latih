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
    let verified = Verified {
        body: b"Kopi".to_vec(),
        key: KeySlot::Current,
    };
    let verifier = Verifier::hmac("tok-secret", Some("tok-next")).unwrap();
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
