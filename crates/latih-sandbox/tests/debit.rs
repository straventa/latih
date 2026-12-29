//! E-wallet and direct debit: services 54 to 58.

mod common;

use common::*;
use latih_core::Verifier;
use latih_sandbox::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const CREATE: &str = "/v1.0/debit/payment-host-to-host";
const STATUS: &str = "/v1.0/debit/status";
const CANCEL: &str = "/v1.0/debit/cancel";
const REFUND: &str = "/v1.0/debit/refund";
const BACK: &str = "http://localhost:3000/done";

fn order(number: &str, value: &str) -> Value {
    json!({ "partnerReferenceNo": number, "amount": money(value) })
}

fn url(kind: &str, url: &str) -> Value {
    json!({ "url": url, "type": kind, "isDeeplink": "N" })
}

fn create_with(app: &mut App, body: Value) -> String {
    let (code, body) = app.post(CREATE, body);
    assert_eq!(code, "2005400", "{body}");
    body["referenceNo"].as_str().unwrap().into()
}

fn create(app: &mut App, number: &str) -> String {
    create_with(app, order(number, "10000.00"))
}

fn query(app: &mut App, reference: &str) -> Value {
    let (code, body) = app.post(
        STATUS,
        json!({ "originalReferenceNo": reference, "serviceCode": "54" }),
    );
    assert_eq!(code, "2005500", "{body}");
    body
}

fn act(app: &mut App, action: &str, reference: &str) -> Result<Outcome, CommandError> {
    app.json_command(json!({ "type": "debit", "action": action, "reference_no": reference }))
}

fn refund(app: &mut App, number: &str, value: Option<&str>) -> (String, Value) {
    let mut body = json!({ "originalPartnerReferenceNo": "order-1", "partnerRefundNo": number });
    if let Some(value) = value {
        body["refundAmount"] = money(value);
    }
    app.post(REFUND, body)
}

#[test]
fn full_payment() {
    let mut app = App::new();
    let mut body = order("order-1", "10000.00");
    body["urlParams"] = json!([url("PAY_RETURN", BACK)]);
    body["externalStoreId"] = "store-1".into();
    let (code, created) = app.post(CREATE, body);
    assert_eq!(code, "2005400", "{created}");
    let reference = created["referenceNo"].as_str().unwrap().to_string();
    assert_eq!(created["partnerReferenceNo"], "order-1");
    assert_eq!(
        created["webRedirectUrl"],
        format!("http://127.0.0.1:8520/pay/{reference}")
    );
    assert_eq!(app.view().payments[0].status, "03");
    assert_eq!(app.view().payments[0].product, Product::Debit);
    assert!(app.due().is_empty(), "nothing is paid yet");

    let outcome = act(&mut app, "approve", &reference).unwrap();
    assert_eq!(outcome.data["return_url"], BACK);
    let due = app.due();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].url, "http://127.0.0.1:3000/api/v1.0/debit/notify");
    verify(&Verifier::rsa(PROVIDER_PUBLIC, None).unwrap(), &due[0]).unwrap();
    let notice = json_of(&due[0]);
    assert_eq!(notice["originalReferenceNo"], reference.as_str());
    assert_eq!(notice["originalPartnerReferenceNo"], "order-1");
    assert_eq!(notice["latestTransactionStatus"], "00");
    assert_eq!(notice["amount"], money("10000.00"));
    assert_eq!(notice["finishedTime"], TIMESTAMP);
    assert_eq!(notice["externalStoreId"], "store-1");

    app.answer(due[0].id, 200, json!({ "responseCode": "2005600" }));
    assert_eq!(app.sandbox.next_due(), None);
    assert_eq!(app.view().callbacks[0].outcome, CallbackOutcome::Succeeded);
    let body = query(&mut app, &reference);
    assert_eq!(body["latestTransactionStatus"], "00");
    assert_eq!(body["transAmount"], money("10000.00"));
    assert_eq!(body["paidTime"], TIMESTAMP);
    assert!(body.get("refundHistory").is_none());
    for action in ["approve", "reject", "expire"] {
        let again = act(&mut app, action, &reference);
        assert!(matches!(again, Err(CommandError::NotAllowed(_))));
    }
}

#[test]
fn reject_and_the_return_address() {
    let mut app = App::new();
    let mut body = order("order-1", "1.00");
    body["urlParams"] = json!([url("PAY_RETURN", BACK)]);
    let reference = create_with(&mut app, body);
    let outcome = act(&mut app, "reject", &reference).unwrap();
    assert_eq!(outcome.data["return_url"], BACK);
    assert_eq!(json_of(&app.due()[0])["latestTransactionStatus"], "06");
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "06");

    // No address, a host that is not allowed, and a scheme that is not http.
    let others = [
        None,
        Some("https://evil.example/x"),
        Some("javascript:alert(1)"),
    ];
    for (number, other) in others.into_iter().enumerate() {
        let mut body = order(&format!("other-{number}"), "1.00");
        if let Some(other) = other {
            body["urlParams"] = json!([url("PAY_RETURN", other)]);
        }
        let reference = create_with(&mut app, body);
        let outcome = act(&mut app, "approve", &reference).unwrap();
        assert_eq!(outcome.data, Value::Null, "{other:?}");
    }
}

#[test]
fn pay_notify_wins_over_the_callback_address() {
    let mut app = App::new();
    let mut body = order("order-1", "1.00");
    let hook = "http://127.0.0.1:4000/hook?a=1";
    body["urlParams"] = json!([url("PAY_NOTIFY", hook)]);
    let reference = create_with(&mut app, body);
    act(&mut app, "approve", &reference).unwrap();
    let due = app.due();
    assert_eq!(due[0].url, hook);
    verify(&Verifier::rsa(PROVIDER_PUBLIC, None).unwrap(), &due[0]).unwrap();
}

#[test]
fn url_params_are_checked() {
    let mut app = App::new();
    let cases = [
        ("4005401", json!("x")),
        ("4005401", json!(["x"])),
        (
            "4005402",
            json!([{ "type": "PAY_RETURN", "isDeeplink": "N" }]),
        ),
        ("4005402", json!([{ "url": BACK, "isDeeplink": "N" }])),
        ("4005402", json!([{ "url": BACK, "type": "PAY_RETURN" }])),
        ("4005401", json!([url("OTHER", BACK)])),
        (
            "4005401",
            json!([{ "url": BACK, "type": "PAY_RETURN", "isDeeplink": "yes" }]),
        ),
        ("4005401", json!([url("PAY_RETURN", &"a".repeat(513))])),
        (
            "4005401",
            json!([url("PAY_NOTIFY", "https://evil.example/x")]),
        ),
    ];
    for (expected, params) in cases {
        let mut body = order("order-1", "1.00");
        body["urlParams"] = params.clone();
        assert_eq!(app.post(CREATE, body).0, expected, "{params}");
    }
    assert!(app.view().payments.is_empty());
}

#[test]
fn expiry() {
    let mut app = App::new();
    let reference = create(&mut app, "default");
    let mut short = order("short", "1.00");
    short["validUpTo"] = "2026-01-15T10:01:00+07:00".into();
    let short = create_with(&mut app, short);

    app.now += 60_000;
    assert_eq!(query(&mut app, &short)["latestTransactionStatus"], "08");
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "03");
    app.command(Command::AdvanceClock { seconds: 14 * 60 })
        .unwrap();
    app.token = app.fetch_token();
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "08");
    assert!(app.due().is_empty(), "expiry sends nothing");
    assert!(act(&mut app, "approve", &reference).is_err());

    let forced = create(&mut app, "forced");
    act(&mut app, "expire", &forced).unwrap();
    assert_eq!(query(&mut app, &forced)["latestTransactionStatus"], "08");

    let mut past = order("past", "1.00");
    past["validUpTo"] = "2020-01-01T00:00:00Z".into();
    assert_eq!(app.post(CREATE, past).0, "4005401");
}

#[test]
fn refunds_from_the_app_and_the_screen() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    assert_eq!(refund(&mut app, "r0", None).0, "4045800");
    act(&mut app, "approve", &reference).unwrap();
    let (code, body) = refund(&mut app, "r1", Some("4000.00"));
    assert_eq!(code, "2005800", "{body}");
    assert_eq!(body["originalReferenceNo"], reference.as_str());
    assert_eq!(body["partnerRefundNo"], "r1");
    assert_eq!(body["refundTime"], TIMESTAMP);
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "00");

    let part =
        json!({ "type": "debit", "action": "refund", "reference_no": reference, "amount": "1.00" });
    app.json_command(part).unwrap();
    let bad =
        json!({ "type": "debit", "action": "refund", "reference_no": reference, "amount": "1" });
    assert!(matches!(
        app.json_command(bad),
        Err(CommandError::Invalid(_))
    ));
    act(&mut app, "refund", &reference).unwrap();
    assert!(act(&mut app, "refund", &reference).is_err());

    let status = query(&mut app, &reference);
    assert_eq!(status["latestTransactionStatus"], "04");
    let history = status["refundHistory"].as_array().unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[0]["partnerRefundNo"], "r1");
    assert_eq!(history[0]["refundAmount"], money("4000.00"));
    assert_eq!(history[0]["refundStatus"], "00");
    assert_eq!(history[0]["refundDate"], TIMESTAMP);
    assert_eq!(app.view().payments[0].refunded, Money(1_000_000));
}

#[test]
fn cancel_only_before_the_end() {
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    let body = json!({ "originalPartnerReferenceNo": "order-1" });
    let (code, reply) = app.post(CANCEL, body.clone());
    assert_eq!(code, "2005700", "{reply}");
    assert_eq!(reply["originalReferenceNo"], reference.as_str());
    assert_eq!(reply["cancelTime"], TIMESTAMP);
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "05");
    assert_eq!(app.post(CANCEL, body).0, "4055701");
}

#[test]
fn statuses_offer_their_actions() {
    let mut app = App::new();
    let shown = |app: &App| {
        let payment = app.view().payments.pop().unwrap();
        let actions: Vec<String> = payment
            .actions
            .iter()
            .map(|a| {
                serde_json::to_value(a).unwrap()["action"]
                    .as_str()
                    .unwrap()
                    .into()
            })
            .collect();
        (payment.status, actions.join(" "))
    };
    let pair = |status: &str, actions: &str| (status.to_string(), actions.to_string());

    let paid = create(&mut app, "order-1");
    assert_eq!(shown(&app), pair("03", "approve reject expire notify"));
    act(&mut app, "approve", &paid).unwrap();
    assert_eq!(shown(&app), pair("00", "refund notify"));
    act(&mut app, "refund", &paid).unwrap();
    assert_eq!(shown(&app), pair("04", "notify"));

    let reference = create(&mut app, "cancel");
    app.post(CANCEL, json!({ "originalPartnerReferenceNo": "cancel" }));
    assert_eq!(shown(&app), pair("05", "notify"));
    assert!(act(&mut app, "approve", &reference).is_err());
    let failed = create(&mut app, "reject");
    act(&mut app, "reject", &failed).unwrap();
    assert_eq!(shown(&app), pair("06", "notify"));
    let expired = create(&mut app, "expire");
    act(&mut app, "expire", &expired).unwrap();
    assert_eq!(shown(&app), pair("08", "notify"));

    let unknown = act(&mut app, "approve", "no-such-reference");
    assert_eq!(unknown, Err(CommandError::NotFound));
}

#[test]
fn every_callback_fault() {
    let faults = [
        (Fault::BadSignature, 1),
        (Fault::MissingSignature, 1),
        (Fault::EmptySignature, 1),
        (Fault::TamperedBody, 1),
        (Fault::WrongPath, 1),
        (Fault::WrongAmount, 1),
        (Fault::NotPaid, 1),
        (Fault::DuplicateSameId, 2),
        (Fault::DuplicateNewId, 2),
        (Fault::Concurrent, 5),
        (Fault::Reordered, 2),
        (Fault::Dropped, 0),
        (Fault::Late, 1),
        (Fault::ForgedToken, 1),
    ];
    for (fault, calls) in faults {
        let mut config = config();
        if fault == Fault::ForgedToken {
            config.callback_signing = Signing::Hmac;
        }
        let mut app = App::with(config);
        let reference = create(&mut app, "order-1");
        let command = json!({
            "type": "debit", "action": "notify", "reference_no": reference, "fault": fault,
        });
        app.json_command(command).unwrap();
        // The older notice and the late one are due later.
        let mut due = app.due();
        app.now += 60_000;
        due.extend(app.due());
        assert_eq!(due.len(), calls, "{fault:?}");
        assert_eq!(app.view().payments[0].status, "03", "a notice pays nothing");
    }

    // A fault that cannot be made changes nothing.
    let mut app = App::new();
    let reference = create(&mut app, "order-1");
    for action in ["approve", "reject"] {
        let command = json!({
            "type": "debit", "action": action, "reference_no": reference, "fault": "forged_token",
        });
        assert!(app.json_command(command).is_err());
        assert_eq!(app.view().payments[0].status, "03");
    }
}

#[test]
fn a_payment_survives_save_and_load() {
    let mut app = App::new();
    let mut body = order("order-1", "1.00");
    body["urlParams"] = json!([
        url("PAY_RETURN", BACK),
        url("PAY_NOTIFY", "http://127.0.0.1:4000/hook"),
    ]);
    let reference = create_with(&mut app, body);
    let saved = serde_json::to_string(&app.sandbox).unwrap();
    app.sandbox = serde_json::from_str(&saved).unwrap();
    let outcome = act(&mut app, "approve", &reference).unwrap();
    assert_eq!(outcome.data["return_url"], BACK);
    let due = app.due();
    assert_eq!(due[0].url, "http://127.0.0.1:4000/hook");
    let saved = serde_json::to_string(&app.sandbox).unwrap();
    app.sandbox = serde_json::from_str(&saved).unwrap();
    app.answer(due[0].id, 200, json!({ "responseCode": "2005600" }));
    assert_eq!(app.view().callbacks[0].outcome, CallbackOutcome::Succeeded);
    assert_eq!(query(&mut app, &reference)["latestTransactionStatus"], "00");
}

#[test]
fn demo_app_round_trips_in_both_modes() {
    for signing in [Signing::Rsa, Signing::Hmac] {
        let mut config = config();
        config.callback_signing = signing;
        let mut app = App::with(config);
        let mut demo = DemoApp::new(DemoConfig {
            client_id: CLIENT_ID.into(),
            client_secret: SECRET.into(),
            private_key: APP_PRIVATE.into(),
            provider_public_key: PROVIDER_PUBLIC.into(),
            callback_signing: signing,
        })
        .unwrap();
        let amount = "10000.00".into();
        let action = DemoAction::CreateDebit { amount };
        let created = demo.perform(&mut app.sandbox, &action, app.now);
        assert_eq!(created.status, 200, "{}", body_of(&created));
        let reference: String = body_of(&created)["referenceNo"].as_str().unwrap().into();
        act(&mut app, "approve", &reference).unwrap();
        loop {
            let due = app.due();
            if due.is_empty() {
                break;
            }
            for delivery in due {
                let result = demo.answer(&delivery, app.now);
                app.sandbox.delivered(delivery.id, result, app.now);
            }
        }
        assert_eq!(demo.orders()[0].credits, 1, "{signing:?}");
        assert!(app
            .view()
            .callbacks
            .iter()
            .all(|c| c.outcome == CallbackOutcome::Succeeded));
        let query = DemoAction::QueryDebit {
            reference_no: reference,
        };
        let found = demo.perform(&mut app.sandbox, &query, app.now);
        assert_eq!(body_of(&found)["latestTransactionStatus"], "00");
    }
}

/// The codes in the `Errors:` line of a service in the contracts.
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
    config.limits.max_refunds = 1;
    let mut app = App::with(config.clone());
    create(&mut app, "pending");
    let paid = create(&mut app, "order-1");
    act(&mut app, "approve", &paid).unwrap();
    assert_eq!(refund(&mut app, "used", Some("1.00")).0, "2005800");

    // Path, service, a good request, and the refusals with a cause.
    type Case = (
        &'static str,
        &'static str,
        Value,
        Vec<(&'static str, Value)>,
    );
    let of = |partner: &str, number: &str| json!({ "originalPartnerReferenceNo": partner, "partnerRefundNo": number });
    let worth = |mut body: Value, value: &str| {
        body["refundAmount"] = money(value);
        body
    };
    let cases: Vec<Case> = vec![
        (
            CREATE,
            "54",
            order("new", "1.00"),
            vec![
                ("4005401", order("a", "1")),
                ("4005402", json!({ "partnerReferenceNo": "a" })),
                ("4035402", order("big", "20000.01")),
                ("4045418", order("order-1", "2.00")),
                ("4095401", order("order-1", "10000.00")),
            ],
        ),
        (
            STATUS,
            "55",
            json!({ "originalPartnerReferenceNo": "pending", "serviceCode": "54" }),
            vec![
                (
                    "4005501",
                    json!({ "originalReferenceNo": "x", "serviceCode": "47" }),
                ),
                ("4005502", json!({ "serviceCode": "54" })),
                (
                    "4045501",
                    json!({ "originalReferenceNo": "x", "serviceCode": "54" }),
                ),
            ],
        ),
        (
            CANCEL,
            "57",
            json!({ "originalPartnerReferenceNo": "pending" }),
            vec![
                ("4005701", json!({ "originalPartnerReferenceNo": 1 })),
                ("4005702", json!({})),
                ("4045701", json!({ "originalPartnerReferenceNo": "x" })),
                (
                    "4055701",
                    json!({ "originalPartnerReferenceNo": "order-1" }),
                ),
                (
                    "4005701",
                    json!({ "originalPartnerReferenceNo": "pending",
                    "amount": money("999.00") }),
                ),
            ],
        ),
        (
            REFUND,
            "58",
            of("order-1", "n"),
            vec![
                ("4005801", json!({ "originalPartnerReferenceNo": 1 })),
                (
                    "4005802",
                    json!({ "originalPartnerReferenceNo": "order-1" }),
                ),
                ("4035815", of("order-1", "a")),
                ("4045800", of("pending", "a")),
                ("4045801", of("x", "a")),
                ("4045813", worth(of("order-1", "a"), "10000.00")),
                ("4045818", of("order-1", "used")),
                ("4095801", worth(of("order-1", "used"), "1.00")),
            ],
        ),
    ];

    for (path, service, good, natural) in cases {
        let mut seen = BTreeSet::new();
        for (expected, body) in natural {
            let (code, reply) = app.post(path, body);
            assert_eq!(code, expected, "{reply}");
            seen.insert(code);
        }
        let code = |reply: (u16, Value)| reply.1["responseCode"].as_str().unwrap().to_string();
        let request = app.signed("POST", path, b"[]");
        seen.insert(code(app.send(&request)));

        let good_token = std::mem::replace(&mut app.token, "unknown".into());
        seen.insert(app.post(path, good.clone()).0);
        app.token = good_token;

        let mut request = app.signed("POST", path, good.to_string().as_bytes());
        request.body.extend_from_slice(b"1");
        seen.insert(code(app.send(&request)));

        let request = app.signed("POST", path, b"{}");
        app.send(&request);
        seen.insert(code(app.send(&request)));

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
fn provider_faults_apply() {
    let mut app = App::new();
    let set = |app: &mut App, reply: Value| {
        app.json_command(json!({ "type": "next_reply", "reply": reply }))
            .unwrap();
    };
    set(&mut app, json!({ "kind": "timeout", "delay_ms": 9000 }));
    assert_eq!(app.post(CREATE, order("a", "1.00")).0, "5045400");
    assert_eq!(app.view().payments.len(), 1, "the work was done");
    set(&mut app, json!({ "kind": "pending" }));
    let body = json!({ "originalPartnerReferenceNo": "a", "serviceCode": "54" });
    assert_eq!(app.post(STATUS, body).0, "2025500");
}

#[test]
fn the_largest_amount_and_the_default_end() {
    let mut config = config();
    config.limits.max_amount = 2_000_000;
    let mut app = App::with(config);
    create_with(&mut app, order("most", "20000.00"));
    assert_eq!(app.post(CREATE, order("over", "20000.01")).0, "4035402");
    let end = app.view().payments[0].expires_at.clone();
    assert_eq!(end, Some(timestamp(NOW + 15 * 60_000)));
}
