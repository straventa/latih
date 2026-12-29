mod common;

use common::*;
use latih_core::Verifier;
use latih_sandbox::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const GENERATE: &str = "/v1.0/qr/qr-mpm-generate";
const QUERY: &str = "/v1.0/qr/qr-mpm-query";
const CANCEL: &str = "/v1.0/qr/qr-mpm-cancel";
const REFUND: &str = "/v1.0/qr/qr-mpm-refund";

fn order(number: &str, value: &str) -> Value {
    json!({ "partnerReferenceNo": number, "amount": money(value) })
}

fn create(app: &mut App, number: &str) -> String {
    let (code, body) = app.post(GENERATE, order(number, "10000.00"));
    assert_eq!(code, "2004700", "{body}");
    body["referenceNo"].as_str().unwrap().into()
}

fn query(app: &mut App, reference: &str) -> Value {
    let (code, body) = app.post(
        QUERY,
        json!({ "originalReferenceNo": reference, "serviceCode": "47" }),
    );
    assert_eq!(code, "2005100", "{body}");
    body
}

fn pay(app: &mut App, reference: &str) {
    app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }))
        .unwrap();
}

/// The app's requests are signed over the minified body. Hashing the bytes as
/// sent is the common mistake that only callbacks forgive (A5).
#[test]
fn a_pretty_body_signed_without_minifying_is_refused() {
    let pretty = "{\n  \"partnerReferenceNo\": \"pretty\",\n  \"amount\": \
                  { \"value\": \"10000.00\", \"currency\": \"IDR\" }\n}";
    // SHA-256 of those bytes, as they are.
    let hash = "578a11219e71dac73d13f2bfc44e56842c3501d7a014672d5e192284038db06b";
    let mut app = App::new();
    let mut request = app.signed("POST", GENERATE, pretty.as_bytes());
    let good = app.send(&request);
    assert_eq!(good.1["responseCode"], "2004700", "{}", good.1);

    request = app.signed("POST", GENERATE, pretty.as_bytes());
    let string = format!("POST:{GENERATE}:{}:{hash}:{TIMESTAMP}", app.token);
    let signature = latih_core::sign_hmac(SECRET, &string).unwrap();
    for header in &mut request.headers.0 {
        if header.0 == "X-SIGNATURE" {
            header.1.clone_from(&signature);
        }
    }
    let (_, body) = app.send(&request);
    assert_eq!(body["responseCode"], "4014700", "{body}");
}

#[test]
fn full_payment() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    let shown = &app.view().payments[0];
    assert_eq!(
        shown.details["qr_content"],
        format!("LATIH-TEST-{reference}")
    );
    assert_eq!(shown.status, "03");
    assert!(app.due().is_empty());

    pay(&mut app, &reference);
    assert_eq!(app.sandbox.next_due(), Some(NOW));
    let due = app.due();
    assert_eq!(due.len(), 1);
    assert_eq!(
        due[0].url,
        "http://127.0.0.1:3000/api/v1.0/qr/qr-mpm-notify"
    );
    let verifier = Verifier::rsa(PROVIDER_PUBLIC, None).unwrap();
    verify(&verifier, &due[0]).unwrap();
    let notice = json_of(&due[0]);
    assert_eq!(notice["originalReferenceNo"], reference.as_str());
    assert_eq!(notice["originalPartnerReferenceNo"], "order-1");
    assert_eq!(notice["latestTransactionStatus"], "00");
    assert_eq!(notice["amount"], money("10000.00"));

    app.answer(due[0].id, 200, json!({ "responseCode": "2005200" }));
    assert_eq!(app.sandbox.next_due(), None);
    let view = app.view();
    assert_eq!(view.callbacks[0].outcome, CallbackOutcome::Succeeded);
    let body = query(&mut app, &reference);
    assert_eq!(body["latestTransactionStatus"], "00");
    assert_eq!(body["paidTime"], TIMESTAMP);
    let again =
        app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }));
    assert!(matches!(again, Err(CommandError::NotAllowed(_))));
}

#[test]
fn a_payment_survives_save_and_load() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    pay(&mut app, &reference);
    let due = app.due();
    let saved = serde_json::to_string(&app.sandbox).unwrap();
    app.sandbox = serde_json::from_str(&saved).unwrap();
    app.answer(due[0].id, 200, json!({ "responseCode": "2005200" }));
    assert_eq!(app.view().callbacks[0].outcome, CallbackOutcome::Succeeded);
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "00");
}

#[test]
fn expiry_and_failure() {
    let mut app = App::new();
    let reference = create(&mut app, "default");
    let mut short = order("short", "10000.00");
    short["validityPeriod"] = "2026-01-15T10:01:00+07:00".into();
    let (_, short) = app.post(GENERATE, short);
    let short = short["referenceNo"].as_str().unwrap().to_string();

    app.now += 60_000;
    assert_eq!(query(&mut app, &short)["latestTransactionStatus"], "08");
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "03");
    app.command(Command::AdvanceClock { seconds: 14 * 60 })
        .unwrap();
    app.token = app.fetch_token();
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "08");
    assert!(app.due().is_empty(), "expiry sends nothing");
    let late =
        app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }));
    assert!(late.is_err());

    let forced = create(&mut app, "forced");
    app.json_command(json!({ "type": "qris", "action": "expire", "reference_no": forced }))
        .unwrap();
    assert_eq!(query(&mut app, &forced)["latestTransactionStatus"], "08");

    let failed = create(&mut app, "failed");
    app.json_command(json!({ "type": "qris", "action": "fail", "reference_no": failed }))
        .unwrap();
    assert_eq!(json_of(&app.due()[0])["latestTransactionStatus"], "06");

    let mut past = order("past", "1.00");
    past["validityPeriod"] = "2020-01-01T00:00:00Z".into();
    assert_eq!(app.post(GENERATE, past).0, "4004701");
}

fn refund(app: &mut App, number: &str, value: Option<&str>) -> (String, Value) {
    let mut body = json!({ "originalPartnerReferenceNo": "order-1", "partnerRefundNo": number });
    if let Some(value) = value {
        body["refundAmount"] = money(value);
    }
    app.post(REFUND, body)
}

#[test]
fn refunds_stop_at_the_paid_amount() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    assert_eq!(refund(&mut app, "r0", None).0, "4047800");
    pay(&mut app, &reference);
    assert_eq!(refund(&mut app, "r1", Some("4000.00")).0, "2007800");
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "00");
    assert_eq!(refund(&mut app, "r1", Some("4000.00")).0, "4097801");
    assert_eq!(refund(&mut app, "r1", Some("1.00")).0, "4047818");
    assert_eq!(refund(&mut app, "r2", Some("6000.01")).0, "4047813");
    let (code, body) = refund(&mut app, "r3", None);
    assert_eq!(code, "2007800");
    assert_eq!(body["refundAmount"], money("6000.00"));
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "04");
    assert_eq!(refund(&mut app, "r4", None).0, "4047800");
    assert_eq!(app.view().payments[0].refunded, Money(1_000_000));
}

#[test]
fn refund_from_the_screen() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    pay(&mut app, &reference);
    let part =
        json!({ "type": "qris", "action": "refund", "reference_no": reference, "amount": "1.00" });
    app.json_command(part).unwrap();
    let all = json!({ "type": "qris", "action": "refund", "reference_no": reference });
    app.json_command(all.clone()).unwrap();
    assert_eq!(app.view().payments[0].status, "04");
    assert!(app.json_command(all).is_err());
}

#[test]
fn cancel_only_before_the_end() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    let body = json!({ "originalReferenceNo": reference, "merchantId": "m", "reason": "test" });
    assert_eq!(app.post(CANCEL, body.clone()).0, "2007700");
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "05");
    assert_eq!(app.post(CANCEL, body).0, "4057701");
}

/// The codes in the `Errors:` line of each QRIS service in the contracts.
fn documented(service: &str) -> BTreeSet<String> {
    include_str!("../../../docs/contracts.md")
        .lines()
        .filter(|line| line.starts_with("Errors: "))
        .flat_map(|line| line.split('`'))
        .filter(|code| code.len() == 7 && code.bytes().all(|b| b.is_ascii_digit()))
        .filter(|code| &code[3..5] == service)
        .map(str::to_string)
        .collect()
}

#[test]
fn every_error_code_is_reachable() {
    let mut config = config();
    config.limits.max_amount = 2_000_000;
    let mut app = App::with(config.clone());
    let pending = create(&mut app, "pending");
    let paid = create(&mut app, "order-1");
    pay(&mut app, &paid);
    assert_eq!(refund(&mut app, "used", Some("1.00")).0, "2007800");

    let valid = [
        (GENERATE, "47", order("new", "1.00")),
        (
            QUERY,
            "51",
            json!({ "originalReferenceNo": pending, "serviceCode": "47" }),
        ),
        (
            CANCEL,
            "77",
            json!({ "originalReferenceNo": pending, "merchantId": "m", "reason": "r" }),
        ),
        (
            REFUND,
            "78",
            json!({ "originalPartnerReferenceNo": "order-1", "partnerRefundNo": "n" }),
        ),
    ];
    let natural: [&[(&str, Value)]; 4] = [
        &[
            (
                "4004701",
                json!({ "partnerReferenceNo": "a", "amount": money("1") }),
            ),
            ("4004702", json!({ "partnerReferenceNo": "a" })),
            ("4034702", order("big", "20000.01")),
            ("4044718", order("order-1", "2.00")),
            ("4094701", order("order-1", "10000.00")),
        ],
        &[
            (
                "4005101",
                json!({ "originalReferenceNo": "x", "serviceCode": "54" }),
            ),
            ("4005102", json!({ "serviceCode": "47" })),
            (
                "4045101",
                json!({ "originalReferenceNo": "x", "serviceCode": "47" }),
            ),
        ],
        &[
            ("4007701", json!({ "merchantId": 1, "reason": "r" })),
            (
                "4007702",
                json!({ "originalReferenceNo": pending, "reason": "r" }),
            ),
            (
                "4047701",
                json!({ "originalReferenceNo": "x", "merchantId": "m", "reason": "r" }),
            ),
            (
                "4057701",
                json!({ "originalReferenceNo": paid, "merchantId": "m", "reason": "r" }),
            ),
            (
                "4007701",
                json!({ "originalReferenceNo": pending, "merchantId": "m", "reason": "r",
                "amount": money("999.00") }),
            ),
        ],
        &[
            ("4007801", json!({ "originalPartnerReferenceNo": 1 })),
            (
                "4007802",
                json!({ "originalPartnerReferenceNo": "order-1" }),
            ),
            (
                "4047800",
                json!({ "originalPartnerReferenceNo": "pending", "partnerRefundNo": "a" }),
            ),
            (
                "4047801",
                json!({ "originalPartnerReferenceNo": "x", "partnerRefundNo": "a" }),
            ),
            (
                "4047813",
                json!({ "originalPartnerReferenceNo": "order-1", "partnerRefundNo": "a",
                "refundAmount": money("10000.00") }),
            ),
            (
                "4047818",
                json!({ "originalPartnerReferenceNo": "order-1", "partnerRefundNo": "used" }),
            ),
            (
                "4097801",
                json!({ "originalPartnerReferenceNo": "order-1", "partnerRefundNo": "used",
                "refundAmount": money("1.00") }),
            ),
        ],
    ];

    for ((path, service, good), cases) in valid.iter().zip(natural) {
        let mut seen = BTreeSet::new();
        for (expected, body) in cases {
            let (code, reply) = app.post(path, body.clone());
            assert_eq!(&code, expected, "{reply}");
            seen.insert(code);
        }
        let request = app.signed("POST", path, b"[]");
        seen.insert(
            app.send(&request).1["responseCode"]
                .as_str()
                .unwrap()
                .into(),
        );

        let mut request = app.signed("POST", path, good.to_string().as_bytes());
        request.body.extend_from_slice(b"1");
        let (_, reply) = app.send(&request);
        assert!(reply["additionalInfo"]["mistake"].is_string(), "{reply}");
        seen.insert(reply["responseCode"].as_str().unwrap().into());

        let good_token = std::mem::replace(&mut app.token, "unknown".into());
        seen.insert(app.post(path, good.clone()).0);
        app.token = good_token;

        let request = app.signed("POST", path, b"{}");
        app.send(&request);
        seen.insert(
            app.send(&request).1["responseCode"]
                .as_str()
                .unwrap()
                .into(),
        );

        let mut limited = config.clone();
        limited.limits.requests_per_minute = 1;
        let mut limited = App::with(limited);
        seen.insert(limited.post(path, good.clone()).0);

        // The rest has no rule that causes it: it is asked for.
        for code in documented(service).difference(&seen.clone()) {
            let reply = NextReply::Error {
                status: code[..3].parse().unwrap(),
                case: code[5..].parse().unwrap(),
            };
            app.command(Command::NextReply { reply: Some(reply) })
                .unwrap();
            assert_eq!(&app.post(path, good.clone()).0, code);
            seen.insert(code.clone());
        }
        assert_eq!(seen, documented(service), "service {service}");
    }
}

#[test]
fn token_request_codes() {
    let mut app = App::new();
    let code = |app: &mut App, request: &Request| app.send(request).1["responseCode"].clone();
    let mut bad = token_request(r#"{"grantType":"client_credentials"}"#);
    bad.headers.0[3].1 = "AAAA".into();
    assert_eq!(code(&mut app, &bad), "4017300");
    assert_eq!(
        code(&mut app, &token_request(r#"{"grantType":"password"}"#)),
        "4007301"
    );
    assert_eq!(code(&mut app, &token_request("{}")), "4007302");
}

#[test]
fn a_token_lasts_900_seconds() {
    let mut app = App::new();
    app.command(Command::AdvanceClock { seconds: 899 }).unwrap();
    assert_eq!(app.post(GENERATE, order("a", "1.00")).0, "2004700");
    app.command(Command::AdvanceClock { seconds: 1 }).unwrap();
    assert_eq!(app.post(GENERATE, order("b", "1.00")).0, "4014701");
}

#[test]
fn rsa_requests_need_no_token() {
    let mut app = App::new();
    let body = order("a", "1.00").to_string();
    let part = latih_core::Request {
        method: "POST",
        path: GENERATE,
        body: body.as_bytes(),
    };
    let string = latih_core::Signed::Asymmetric { request: part }
        .string_to_sign(TIMESTAMP)
        .unwrap();
    let mut signed = app.signed("POST", GENERATE, body.as_bytes());
    signed.headers.0.retain(|(n, _)| n != "Authorization");
    signed.headers.0[2].1 = latih_core::sign_rsa(APP_PRIVATE, &string).unwrap();
    assert_eq!(app.send(&signed).1["responseCode"], "2004700");
}

#[test]
fn an_external_id_is_free_again_after_jakarta_midnight() {
    let mut app = App::new();
    // The simulated clock starts at 23:59:59 in Jakarta.
    let seconds = 14 * 3600 - 1;
    app.command(Command::AdvanceClock { seconds }).unwrap();
    app.token = app.fetch_token();
    let request = app.signed("POST", GENERATE, order("a", "1.00").to_string().as_bytes());
    assert_eq!(app.send(&request).1["responseCode"], "2004700");
    assert_eq!(app.send(&request).1["responseCode"], "4094700");
    app.now += 999;
    assert_eq!(app.send(&request).1["responseCode"], "4094700");
    app.now += 1;
    // A new day: the ID is free, and the same order is now the duplicate.
    assert_eq!(app.send(&request).1["responseCode"], "4094701");
}

#[test]
fn provider_faults() {
    let mut app = App::new();
    let set = |app: &mut App, reply: Value| {
        app.json_command(json!({ "type": "next_reply", "reply": reply }))
            .unwrap();
    };
    set(
        &mut app,
        json!({ "kind": "error", "status": 500, "case": 0 }),
    );
    assert_eq!(app.post(GENERATE, order("a", "1.00")).0, "5004700");
    assert!(app.view().payments.is_empty());

    set(&mut app, json!({ "kind": "timeout", "delay_ms": 9000 }));
    let request = app.signed("POST", GENERATE, order("a", "1.00").to_string().as_bytes());
    let response = app.sandbox.handle(&request, app.now);
    assert_eq!((response.status, response.delay_ms), (504, 9000));
    assert_eq!(app.view().payments.len(), 1, "the work was done");

    set(&mut app, json!({ "kind": "pending" }));
    assert_eq!(app.post(GENERATE, order("b", "1.00")).0, "2024700");
    assert_eq!(app.post(GENERATE, order("c", "1.00")).0, "2004700");
}

#[test]
fn zero_is_money_except_for_the_qr_amount() {
    let mut app = App::new();
    let mut body = order("fee", "1.00");
    body["feeAmount"] = money("0.00");
    assert_eq!(app.post(GENERATE, body).0, "2004700");
    assert_eq!(app.post(GENERATE, order("zero", "0.00")).0, "4004701");
}

#[test]
fn large_requests_are_not_kept() {
    let mut app = App::new();
    let padding = "a".repeat(60_000);
    for number in 0..100 {
        let mut body = order(&format!("order-{number}"), "10.00");
        body["additionalInfo"] = json!({ "padding": padding });
        let (_, reply) = app.post(GENERATE, body.clone());
        assert_eq!(app.post(GENERATE, body).0, "4094701");
        pay(&mut app, reply["referenceNo"].as_str().unwrap());
        app.now += 1_000;
    }
    let size = serde_json::to_string(&app.sandbox).unwrap().len();
    assert!(size < 1_000_000, "{size}");
}

#[test]
fn money_at_its_limits() {
    let mut config = config();
    config.limits.max_amount = 2_000_000;
    let mut app = App::with(config);
    assert_eq!(app.post(GENERATE, order("most", "20000.00")).0, "2004700");
    assert_eq!(app.post(GENERATE, order("over", "20000.01")).0, "4034702");
    // 16 digits before the point is the longest amount, 17 is not an amount.
    let longest = order("longest", "9999999999999999.99");
    assert_eq!(app.post(GENERATE, longest).0, "4034702");
    for value in [
        "10000000000000000.00",
        "-1.00",
        "+1.00",
        "1.+1",
        "1,00",
        "1.000",
        ".00",
    ] {
        let code = app.post(GENERATE, order("bad", value)).0;
        assert_eq!(code, "4004701", "{value}");
    }
}

#[test]
fn only_rupiah_is_money() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    pay(&mut app, &reference);
    for currency in ["USD", "idr", ""] {
        let amount = json!({ "value": "1.00", "currency": currency });
        let body = json!({ "partnerReferenceNo": "other", "amount": amount });
        assert_eq!(app.post(GENERATE, body).0, "4004701", "{currency}");
        let body = json!({
            "originalPartnerReferenceNo": "order-1", "partnerRefundNo": "r",
            "refundAmount": amount,
        });
        assert_eq!(app.post(REFUND, body).0, "4007801", "{currency}");
    }
    let body = json!({ "partnerReferenceNo": "other", "amount": { "value": "1.00" } });
    assert_eq!(app.post(GENERATE, body).0, "4004702");
    assert_eq!(app.view().payments.len(), 1);
    assert_eq!(app.view().payments[0].refunded, Money(0));
}

#[test]
fn a_qr_is_paid_once() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    pay(&mut app, &reference);
    for action in ["pay", "fail", "expire"] {
        let again = json!({ "type": "qris", "action": action, "reference_no": reference });
        let refused = app.json_command(again);
        assert!(
            matches!(refused, Err(CommandError::NotAllowed(_))),
            "{action}"
        );
    }
    assert_eq!(app.due().len(), 1);
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "00");
}

#[test]
fn a_body_that_is_not_utf8_is_refused() {
    let mut app = App::new();
    let body = b"{\"partnerReferenceNo\":\"\xff\",\
        \"amount\":{\"value\":\"1.00\",\"currency\":\"IDR\"}}";
    let request = app.signed("POST", GENERATE, body);
    let (status, reply) = app.send(&request);
    assert_eq!((status, &reply["responseCode"]), (400, &json!("4004700")));
    assert!(app.view().payments.is_empty());
}

/// The signature covers the bytes, so both sides sign the same text. Of two
/// members with one name, the last one counts.
#[test]
fn the_last_of_two_json_members_counts() {
    let mut app = App::new();
    let body = br#"{"partnerReferenceNo":"a","amount":{"value":"1.00","currency":"IDR"},"amount":{"value":"2.00","currency":"IDR"}}"#;
    let request = app.signed("POST", GENERATE, body);
    assert_eq!(app.send(&request).0, 200);
    assert_eq!(app.view().payments[0].amount, Some(Money(200)));
}

#[test]
fn a_header_sent_twice_is_refused() {
    let mut app = App::new();
    for name in [
        "X-SIGNATURE",
        "X-TIMESTAMP",
        "Authorization",
        "X-EXTERNAL-ID",
        "X-PARTNER-ID",
    ] {
        let mut request = app.signed("POST", GENERATE, order(name, "1.00").to_string().as_bytes());
        let value = request.headers.get(name).unwrap().to_string();
        // The second copy is the same, and the name in another case.
        request.headers.push(&name.to_lowercase(), value);
        let (_, reply) = app.send(&request);
        assert_eq!(reply["responseCode"], "4004701", "{name}");
        let why = format!("{name} is sent twice");
        assert_eq!(reply["additionalInfo"]["mistake"], why);
    }
    assert!(app.view().payments.is_empty());
}

#[test]
fn every_token_request_gives_its_own_token() {
    let mut config = config();
    config.limits.max_tokens = 2;
    let mut app = App::with(config);
    let first = app.token.clone();
    let second = app.fetch_token();
    assert_ne!(first, second);
    assert_eq!(app.post(GENERATE, order("a", "1.00")).0, "2004700");
    // A third one pushes the oldest out.
    app.token = app.fetch_token();
    assert_eq!(app.post(GENERATE, order("b", "1.00")).0, "2004700");
    app.token = second;
    assert_eq!(app.post(GENERATE, order("c", "1.00")).0, "2004700");
    app.token = first;
    assert_eq!(app.post(GENERATE, order("d", "1.00")).0, "4014701");
}

#[test]
fn a_qr_offers_what_its_status_allows() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    let actions = |app: &App| -> Vec<Value> {
        let actions = app.view().payments[0].actions.clone();
        let named = actions.iter().map(|a| serde_json::to_value(a).unwrap());
        named.map(|a| a["action"].clone()).collect()
    };
    assert_eq!(actions(&app), ["pay", "fail", "expire", "notify"]);
    pay(&mut app, &reference);
    assert_eq!(actions(&app), ["refund", "notify"]);
}
