//! The answers to callbacks, with the cases every library shares.

use latih_snap::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Deserialize)]
struct Case {
    reason: String,
    service: String,
    status: u16,
    #[serde(rename = "responseCode")]
    response_code: String,
}

const REASONS: [Reason; 13] = [
    Reason::MissingSignature,
    Reason::MissingTimestamp,
    Reason::MissingToken,
    Reason::WrongClientId,
    Reason::MalformedTimestamp,
    Reason::StaleTimestamp,
    Reason::MalformedBody,
    Reason::BadSignature,
    Reason::RepeatedHeader,
    Reason::InvalidToken,
    Reason::NotFound,
    Reason::InvalidAmount,
    Reason::Internal,
];

fn body(reply: &Reply) -> Value {
    serde_json::from_str(&reply.body).unwrap()
}

#[test]
fn shared_reply_cases() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../../../spec/replies.json")).unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let reason = REASONS
            .into_iter()
            .find(|reason| format!("{reason:?}") == case.reason)
            .unwrap_or_else(|| panic!("unknown reason {}", case.reason));
        let reply = reject(&case.service, reason);
        let name = format!("{} {}", case.reason, case.service);
        assert_eq!(reply.status, case.status, "{name}");
        assert_eq!(body(&reply)["responseCode"], case.response_code, "{name}");
    }
}

#[test]
fn success() {
    let reply = ack("52");
    assert_eq!(reply.status, 200);
    let expected = json!({ "responseCode": "2005200", "responseMessage": "Successful" });
    assert_eq!(body(&reply), expected);

    let fields = json!({
        "virtualAccountData": { "virtualAccountName": "Bu \"Sari\" \u{2615}" },
        "responseCode": "forged",
        "responseMessage": "forged",
    });
    let sent = body(&ack_with("25", fields.as_object().unwrap().clone()));
    assert_eq!(sent["virtualAccountData"], fields["virtualAccountData"]);
    assert_eq!(sent["responseCode"], "2002500");
    assert_eq!(sent["responseMessage"], "Successful");
}

#[test]
fn every_verify_error_keeps_its_name() {
    for error in [
        VerifyError::MissingSignature,
        VerifyError::MissingTimestamp,
        VerifyError::MissingToken,
        VerifyError::WrongClientId,
        VerifyError::MalformedTimestamp,
        VerifyError::StaleTimestamp,
        VerifyError::MalformedBody,
        VerifyError::BadSignature,
    ] {
        assert_eq!(format!("{:?}", Reason::from(error)), format!("{error:?}"));
    }
}

#[test]
fn a_service_code_is_two_digits() {
    for bad in ["", "5", "525", "5x", "\u{665}", "\u{665}\u{662}"] {
        assert!(std::panic::catch_unwind(|| ack(bad)).is_err(), "{bad}");
        let refused = std::panic::catch_unwind(|| reject(bad, Reason::Internal));
        assert!(refused.is_err(), "{bad}");
    }
}

#[test]
fn the_reply_says_what_it_is_and_when() {
    let reply = ack("52");
    let [content_type, timestamp] = &reply.headers;
    assert_eq!(
        content_type,
        &("Content-Type", "application/json".to_string())
    );
    assert_eq!(timestamp.0, "X-TIMESTAMP");
    let sent = latih_core::unix_seconds(&timestamp.1).unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    assert!(now.as_secs().abs_diff(u64::try_from(sent).unwrap()) < 60);
}

#[test]
fn one_header_value() {
    let one = |headers: &[(&'static str, &'static [u8])]| {
        single_header(headers.iter().copied(), "X-SIGNATURE")
    };
    assert_eq!(one(&[("X-TIMESTAMP", b"t")]), Ok(None));
    assert_eq!(one(&[("x-signature", b"a")]), Ok(Some("a")));
    let twice = [("X-SIGNATURE", &b"a"[..]), ("X-SIGNATURE", b"a")];
    assert_eq!(one(&twice), Err(Reason::RepeatedHeader));
    let cases = [("X-Signature", &b"a"[..]), ("x-signature", b"b")];
    assert_eq!(one(&cases), Err(Reason::RepeatedHeader));
    assert_eq!(one(&[("X-SIGNATURE", b"\xff")]), Ok(Some("\u{fffd}")));
}
