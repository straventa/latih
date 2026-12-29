//! The shared parts: config, callbacks, faults, logs, limits and hostile input.

mod common;

use common::*;
use latih_core::{Verifier, VerifyError};
use latih_sandbox::*;
use proptest::prelude::*;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};

const GENERATE: &str = "/v1.0/qr/qr-mpm-generate";

fn created(app: &mut App) -> String {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let number = format!("order-{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let body = json!({ "partnerReferenceNo": number, "amount": money("10000.00") });
    let (_, reply) = app.post(GENERATE, body);
    reply["referenceNo"].as_str().unwrap().into()
}

fn run(
    app: &mut App,
    action: &str,
    reference: &str,
    fault: Fault,
) -> Result<Outcome, CommandError> {
    app.json_command(json!({
        "type": "qris", "action": action, "reference_no": reference, "fault": fault,
    }))
}

/// Deliveries of a forged "paid" callback for an unpaid QR.
fn forged(app: &mut App, fault: Fault) -> Vec<Delivery> {
    let reference = created(app);
    run(app, "notify", &reference, fault).unwrap();
    assert_eq!(app.view().payments.last().unwrap().status, "03");
    app.due()
}

#[test]
fn bad_config_fails() {
    let broken: [fn(&mut Config); 9] = [
        |c| c.client_id = String::new(),
        |c| c.client_secret = " ".into(),
        |c| c.client_secret = APP_PUBLIC.into(),
        |c| c.app_public_key = APP_PRIVATE.into(),
        |c| c.provider_private_key = "x".into(),
        |c| c.other_private_key = c.provider_private_key.clone(),
        |c| c.callback_base_url = Some("ftp://host".into()),
        |c| c.limits.max_log = 0,
        |c| c.limits.retry_seconds = vec![1; 21],
    ];
    for change in broken {
        let mut config = config();
        change(&mut config);
        assert!(Sandbox::new(config).is_err());
    }
}

#[test]
fn faults_as_the_app_sees_them() {
    let mut app = App::new();
    let good = Verifier::rsa(PROVIDER_PUBLIC, None).unwrap();

    for (fault, expected) in [
        (Fault::BadSignature, VerifyError::BadSignature),
        (Fault::MissingSignature, VerifyError::MissingSignature),
        (Fault::EmptySignature, VerifyError::MissingSignature),
        (Fault::TamperedBody, VerifyError::BadSignature),
        (Fault::WrongPath, VerifyError::BadSignature),
    ] {
        let due = forged(&mut app, fault);
        assert_eq!(due.len(), 1);
        assert_eq!(verify(&good, &due[0]), Err(expected), "{fault:?}");
        let header = due[0].headers.get("X-SIGNATURE");
        assert_eq!(header.is_none(), fault == Fault::MissingSignature);
        assert_eq!(json_of(&due[0])["latestTransactionStatus"], "00");
        let amount = &json_of(&due[0])["amount"]["value"];
        let changed = fault == Fault::TamperedBody;
        assert_eq!(amount == "10001.00", changed, "{fault:?}");
        // A refused forgery is not sent again.
        app.answer(due[0].id, 401, json!({ "responseCode": "4015200" }));
        assert_eq!(app.sandbox.next_due(), None);
    }

    let due = forged(&mut app, Fault::WrongAmount);
    verify(&good, &due[0]).unwrap();
    assert_eq!(json_of(&due[0])["amount"], money("10001.00"));

    let due = forged(&mut app, Fault::NotPaid);
    verify(&good, &due[0]).unwrap();
    assert_eq!(json_of(&due[0])["latestTransactionStatus"], "06");
    assert_eq!(json_of(&due[0])["transactionStatusDesc"], "failed");
}

#[test]
fn faults_on_a_real_payment() {
    let good = Verifier::rsa(PROVIDER_PUBLIC, None).unwrap();
    let paid = |fault| {
        let mut app = App::new();
        let reference = created(&mut app);
        run(&mut app, "pay", &reference, fault).unwrap();
        assert_eq!(app.view().payments[0].status, "00");
        app
    };
    let external = |d: &Delivery| d.headers.get("X-EXTERNAL-ID").unwrap().to_string();

    for (fault, count) in [
        (Fault::DuplicateSameId, 2),
        (Fault::DuplicateNewId, 2),
        (Fault::Concurrent, 5),
    ] {
        let due = paid(fault).due();
        assert_eq!(due.len(), count, "{fault:?}");
        for delivery in &due {
            verify(&good, delivery).unwrap();
            assert_eq!(delivery.body, due[0].body);
        }
        let same = external(&due[0]) == external(&due[1]);
        assert_eq!(same, fault != Fault::DuplicateNewId);
        assert_ne!(due[0].id, due[1].id);
    }

    let mut app = paid(Fault::Reordered);
    let first = app.due();
    let first_id = external(&first[0]);
    assert_eq!(json_of(&first[0])["latestTransactionStatus"], "00");
    app.now += 1_000;
    let second = app.due();
    assert_ne!(external(&second[0]), first_id);
    verify(&good, &second[0]).unwrap();
    assert_eq!(json_of(&second[0])["latestTransactionStatus"], "03");

    let mut app = paid(Fault::Dropped);
    assert!(app.due().is_empty());
    assert_eq!(app.sandbox.next_due(), None);
    assert_eq!(app.view().callbacks[0].outcome, CallbackOutcome::Dropped);

    let mut app = paid(Fault::Late);
    assert!(app.due().is_empty());
    assert_eq!(app.sandbox.next_due(), Some(NOW + 60_000));
    app.now += 60_000;
    verify(&good, &app.due()[0]).unwrap();
}

#[test]
fn retries_follow_the_schedule() {
    let mut app = App::new();
    let reference = created(&mut app);
    app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }))
        .unwrap();
    let mut due = app.due();
    let first = due[0].clone();
    for (attempt, minutes) in [2, 10, 30, 90, 210].into_iter().enumerate() {
        // Each of these is a failure.
        match attempt {
            0 => app.answer(due[0].id, 500, json!({ "responseCode": "5005200" })),
            1 => app.answer(due[0].id, 200, json!({ "responseCode": "4015200" })),
            2 => app.answer(due[0].id, 201, json!({ "responseCode": "2005200" })),
            3 => app.answer(due[0].id, 202, json!({ "responseCode": "2025200" })),
            _ => app
                .sandbox
                .delivered(due[0].id, DeliveryResult::Timeout, app.now),
        }
        app.command(Command::AdvanceClock {
            seconds: minutes * 60 - 1,
        })
        .unwrap();
        assert!(app.due().is_empty());
        assert_eq!(app.sandbox.next_due(), Some(app.now + 1_000));
        app.command(Command::AdvanceClock { seconds: 1 }).unwrap();
        due = app.due();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].body, first.body);
        let id = "X-EXTERNAL-ID";
        assert_eq!(due[0].headers.get(id), first.headers.get(id));
        let time = "X-TIMESTAMP";
        assert_ne!(due[0].headers.get(time), first.headers.get(time));
        verify(&Verifier::rsa(PROVIDER_PUBLIC, None).unwrap(), &due[0]).unwrap();
    }
    app.sandbox
        .delivered(due[0].id, DeliveryResult::Failed("refused".into()), app.now);
    assert_eq!(app.sandbox.next_due(), None);
    assert_eq!(app.view().callbacks.len(), 6);
}

#[test]
fn a_delivery_with_no_answer_fails_after_a_minute() {
    let mut app = App::new();
    let reference = created(&mut app);
    app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }))
        .unwrap();
    app.due();
    app.now += 60_000;
    assert!(app.due().is_empty());
    assert_eq!(app.view().callbacks[0].outcome, CallbackOutcome::Failed);
    assert_eq!(app.sandbox.next_due(), Some(app.now + 120_000));
}

fn hmac_config() -> Config {
    let mut config = config();
    config.callback_signing = Signing::Hmac;
    config
}

#[test]
fn hmac_callbacks_first_get_a_token_from_the_app() {
    let mut app = App::with(hmac_config());
    let reference = created(&mut app);
    run(&mut app, "pay", &reference, Fault::Concurrent).unwrap();
    let due = app.due();
    assert_eq!(due.len(), 1);
    assert_eq!(
        due[0].url,
        "http://127.0.0.1:3000/api/v1.0/access-token/b2b"
    );
    let request = latih_core::TokenRequest {
        client_id: due[0].headers.get("X-CLIENT-KEY").unwrap(),
        timestamp: due[0].headers.get("X-TIMESTAMP"),
        signature: due[0].headers.get("X-SIGNATURE"),
    };
    latih_core::TokenVerifier::new(CLIENT_ID, PROVIDER_PUBLIC, None)
        .unwrap()
        .verify_token_request(&request, (NOW / 1000) as i64)
        .unwrap();
    assert!(app.due().is_empty(), "one token request at a time");
    let answer = json!({ "accessToken": "app-token-xyz", "expiresIn": "900" });
    app.answer(due[0].id, 200, answer);
    let due = app.due();
    assert_eq!(due.len(), 5);
    let verifier = Verifier::hmac(SECRET, None).unwrap();
    for delivery in &due {
        verify(&verifier, delivery).unwrap();
        let bearer = delivery.headers.get("Authorization");
        assert_eq!(bearer, Some("Bearer app-token-xyz"));
        assert!(!format!("{delivery:?}").contains("app-token-xyz"));
    }
    app.answer(
        due[0].id,
        200,
        json!({ "responseCode": "2005200", "note": "app-token-xyz" }),
    );
    let view = serde_json::to_string(&app.view()).unwrap();
    assert!(!view.contains("app-token-xyz"), "{view}");

    let forged = forged(&mut app, Fault::ForgedToken);
    verify(&verifier, &forged[0]).unwrap();
    let bearer = forged[0].headers.get("Authorization").unwrap();
    assert!(!bearer.contains("app-token-xyz"));

    let bad = forged_with(&mut app, Fault::BadSignature);
    assert_eq!(verify(&verifier, &bad), Err(VerifyError::BadSignature));

    let mut rsa = App::new();
    let reference = created(&mut rsa);
    let refused = run(&mut rsa, "notify", &reference, Fault::ForgedToken);
    assert!(matches!(refused, Err(CommandError::NotAllowed(_))));
}

fn forged_with(app: &mut App, fault: Fault) -> Delivery {
    forged(app, fault).remove(0)
}

#[test]
fn no_token_from_the_app_is_a_failed_attempt() {
    let mut app = App::with(hmac_config());
    let reference = created(&mut app);
    app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }))
        .unwrap();
    let due = app.due();
    app.answer(due[0].id, 404, json!({}));
    let view = app.view();
    assert_eq!(
        view.callbacks.last().unwrap().outcome,
        CallbackOutcome::Failed
    );
    assert_eq!(app.sandbox.next_due(), Some(NOW + 120_000));
}

#[test]
fn addresses() {
    let mut config = config();
    config.callback_overrides.insert(
        "/v1.0/qr/qr-mpm-notify".into(),
        "https://shop.example/hook?x=1".into(),
    );
    let mut app = App::with(config.clone());
    let due = forged(&mut app, Fault::NotPaid);
    assert_eq!(due[0].url, "https://shop.example/hook?x=1");
    verify(&Verifier::rsa(PROVIDER_PUBLIC, None).unwrap(), &due[0]).unwrap();

    config.callback_base_url = None;
    config.callback_overrides.clear();
    let mut app = App::with(config);
    assert!(forged(&mut app, Fault::NotPaid).is_empty());
    assert_eq!(app.view().callbacks[0].outcome, CallbackOutcome::NotSent);
}

#[test]
fn view_and_logs_hold_no_secret() {
    let mut app = App::new();
    let token = app.token.clone();
    let body = json!({
        "partnerReferenceNo": SECRET,
        "amount": money("1.00"),
        "storeId": token,
        "additionalInfo": { "key": APP_PRIVATE },
    });
    app.post(GENERATE, body);
    let path = format!("{GENERATE}?t={token}&s={SECRET}");
    let mut leaky = app.signed("POST", &path, APP_PRIVATE.as_bytes());
    leaky.headers.push("X-Debug", SECRET);
    app.send(&leaky);
    let reference = app.view().payments[0].reference_no.clone();
    app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }))
        .unwrap();
    let due = app.due();
    app.answer(
        due[0].id,
        500,
        Value::String(format!("{SECRET} {APP_PRIVATE} {token}")),
    );
    let text = format!(
        "{} {:?} {leaky:?}",
        serde_json::to_string(&app.view()).unwrap(),
        app.sandbox
    );
    for hidden in [token.as_str(), SECRET, "-----BEGIN", "MII"] {
        assert!(!text.contains(hidden), "{hidden}: {text}");
    }
}

#[test]
fn lists_stay_within_limits() {
    let mut config = config();
    config.limits.max_payments = 3;
    config.limits.max_log = 4;
    config.limits.max_queue = 2;
    config.limits.max_body = 3000;
    let mut app = App::with(config);
    for _ in 0..10 {
        let reference = created(&mut app);
        run(&mut app, "pay", &reference, Fault::Concurrent).unwrap();
    }
    let view = app.view();
    assert_eq!(view.payments.len(), 3);
    assert_eq!(view.requests.len(), 4);
    assert_eq!(view.waiting_callbacks, 2);
    for _ in 0..5 {
        for delivery in app.due() {
            app.answer(delivery.id, 500, json!({}));
        }
        app.command(Command::AdvanceClock { seconds: 86_400 })
            .unwrap();
    }
    assert!(app.view().callbacks.len() <= 4);

    let large = app.signed("POST", GENERATE, &[b' '; 3001]);
    assert_eq!(app.send(&large).1["responseCode"], "4004700");
    assert!(app.view().requests.last().unwrap().body.len() <= 2048);
    app.command(Command::Reset).unwrap();
    let view = app.view();
    assert!(view.payments.is_empty() && view.requests.is_empty() && view.callbacks.is_empty());
}

/// Runs the command with `printf` in place of `curl` and returns the words.
#[cfg(unix)]
fn words(command: &str) -> Vec<String> {
    let script = command.replacen("curl", "printf '%s\\0'", 1);
    let output = std::process::Command::new("sh")
        .args(["-c", &script])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    text.split_terminator('\0').map(str::to_string).collect()
}

#[cfg(unix)]
#[test]
fn curl_quotes_hostile_values() {
    let hostile = "@a '\"$(echo no)`echo no`\\ ; & | > x\nnext'\\'' *";
    let mut headers = Headers::default();
    headers.push("X-A", hostile);
    headers.push("X-SIGNATURE", "");
    let delivery = Delivery {
        id: DeliveryId(1),
        method: "POST".into(),
        url: format!("http://host/{hostile}"),
        headers,
        body: hostile.as_bytes().to_vec(),
        timeout_ms: 5000,
    };
    let expected = [
        "--globoff",
        "--max-time",
        "5",
        "-X",
        "POST",
        &delivery.url,
        "-H",
        &format!("X-A: {hostile}"),
        "-H",
        "X-SIGNATURE;",
        "--data-raw",
        hostile,
    ];
    assert_eq!(words(&delivery.curl()), expected);
}

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        ".{0,40}",
        Just(String::new()),
        Just("application/json".into()),
        Just(TIMESTAMP.into()),
        Just("9999-12-31T23:59:59-23:59".into()),
        Just("Bearer x".into()),
    ]
}

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<u64>().prop_map(Value::from),
        text().prop_map(Value::from),
        Just(money("1.00")),
        Just(money("9999999999999999.99")),
        Just(json!("47")),
    ];
    let name = prop::sample::select(vec![
        "partnerReferenceNo",
        "amount",
        "serviceCode",
        "originalReferenceNo",
        "originalPartnerReferenceNo",
        "partnerRefundNo",
        "refundAmount",
        "validityPeriod",
        "merchantId",
        "reason",
        "type",
        "action",
        "reference_no",
        "fault",
        "seconds",
        "reply",
        "kind",
        "status",
        "case",
        "delay_ms",
    ]);
    prop::collection::btree_map(name, leaf, 0..8).prop_map(|map| json!(map))
}

fn path() -> impl Strategy<Value = String> {
    prop_oneof![
        prop::sample::select(vec![
            "/v1.0/access-token/b2b",
            "/v1.0/qr/qr-mpm-generate",
            "/v1.0/qr/qr-mpm-query",
            "/v1.0/qr/qr-mpm-cancel",
            "/v1.0/qr/qr-mpm-refund",
        ])
        .prop_map(String::from),
        ".{0,30}",
    ]
}

fn command() -> impl Strategy<Value = Value> {
    let kind = prop::sample::select(vec![
        "advance_clock",
        "next_reply",
        "reset",
        "qris",
        "va",
        "debit",
        "transfer",
    ]);
    let action = prop::sample::select(vec!["pay", "fail", "expire", "refund", "notify", "x"]);
    (kind, action, json_value(), any::<bool>()).prop_map(|(kind, action, mut body, known)| {
        body["type"] = kind.into();
        body["action"] = action.into();
        if known {
            body["reference_no"] = "known".into();
        }
        body
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn arbitrary_input_never_panics(
        calls in prop::collection::vec((path(), json_value(), any::<bool>()), 1..5),
        headers in prop::collection::vec((text(), text()), 0..6),
        raw in prop::collection::vec(any::<u8>(), 0..200),
        commands in prop::collection::vec(command(), 0..8),
        now in any::<u64>(),
    ) {
        let mut app = App::new();
        let reference = created(&mut app);
        for (path, body, signed) in calls {
            let body = body.to_string();
            let mut request = app.signed("POST", &path, body.as_bytes());
            if !signed {
                request.body = raw.clone();
                for (name, value) in &headers {
                    request.headers.0.insert(0, (name.clone(), value.clone()));
                }
            }
            app.sandbox.handle(&request, app.now);
        }
        for mut command in commands {
            if command["reference_no"] == "known" {
                command["reference_no"] = reference.as_str().into();
            }
            if let Ok(command) = serde_json::from_value::<Command>(command) {
                let _ = app.sandbox.command(command, now);
            }
            for delivery in app.sandbox.take_due(now) {
                delivery.curl();
                let result = DeliveryResult::Answer { status: 200, body: raw.clone() };
                app.sandbox.delivered(delivery.id, result, now);
            }
        }
        app.sandbox.next_due();
        app.sandbox.view(now);
        app.sandbox.handle(&request("GET", "/", &[], &raw), now);
    }
}

fn pay(app: &mut App) {
    let reference = created(app);
    app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }))
        .unwrap();
}

#[test]
fn the_token_request_to_the_app_uses_the_real_clock() {
    let mut app = App::with(hmac_config());
    app.command(Command::AdvanceClock { seconds: 600 }).unwrap();
    app.token = app.fetch_token();
    pay(&mut app);
    let due = app.due();
    let request = latih_core::TokenRequest {
        client_id: CLIENT_ID,
        timestamp: due[0].headers.get("X-TIMESTAMP"),
        signature: due[0].headers.get("X-SIGNATURE"),
    };
    latih_core::TokenVerifier::new(CLIENT_ID, PROVIDER_PUBLIC, None)
        .unwrap()
        .verify_token_request(&request, (app.now / 1000) as i64)
        .unwrap();
}

#[test]
fn a_clock_move_does_not_end_a_request_in_flight() {
    let mut app = App::new();
    pay(&mut app);
    let due = app.due();
    app.command(Command::AdvanceClock { seconds: 60 }).unwrap();
    assert!(app.due().is_empty());
    app.answer(due[0].id, 200, json!({ "responseCode": "2005200" }));
    let view = app.view();
    assert_eq!(view.callbacks[0].outcome, CallbackOutcome::Succeeded);
    assert_eq!(app.sandbox.next_due(), None);
}

#[test]
fn the_next_time_to_call_is_never_in_the_past() {
    let mut app = App::new();
    pay(&mut app);
    let refused = app.command(Command::AdvanceClock { seconds: u64::MAX });
    assert!(matches!(refused, Err(CommandError::Invalid(_))));
    let due = app.due();
    assert!(app.sandbox.next_due().is_none_or(|at| at > app.now));
    app.answer(due[0].id, 500, json!({}));
    assert!(app.due().is_empty());
    assert!(app.sandbox.next_due().is_none_or(|at| at > app.now));
}

#[test]
fn an_echoed_app_token_is_hidden_after_it_is_dropped() {
    let mut app = App::with(hmac_config());
    let reference = created(&mut app);
    run(&mut app, "pay", &reference, Fault::Concurrent).unwrap();
    let due = app.due();
    let token = json!({ "accessToken": "app-token-one", "expiresIn": "900" });
    app.answer(due[0].id, 200, token);
    let due = app.due();
    let echo =
        json!({ "responseCode": "4015201", "responseMessage": "Invalid token app-token-one" });
    // The first 401 drops the token; the others still carry it.
    app.answer(due[0].id, 401, echo.clone());
    app.answer(due[1].id, 401, echo.clone());
    app.command(Command::AdvanceClock { seconds: 7200 })
        .unwrap();
    let due_again = app.due();
    let token = json!({ "accessToken": "app-token-two", "expiresIn": "900" });
    app.answer(due_again[0].id, 200, token);
    // A late answer to a call that carried the first token.
    app.answer(due[2].id, 401, echo);
    let view = serde_json::to_string(&app.view()).unwrap();
    assert!(!view.contains("app-token-"), "{view}");
}

#[test]
fn every_request_counts_towards_the_rate_limit() {
    let mut config = config();
    config.limits.requests_per_minute = 3;
    let mut app = App::with(config);
    let unknown = app.signed("POST", "/x", b"{}");
    assert_eq!(app.send(&unknown).0, 404);
    let large = app.signed("POST", GENERATE, &vec![b'a'; 70_000]);
    assert_eq!(app.send(&large).1["responseCode"], "4004700");
    assert!(app.view().requests.last().unwrap().body.len() < 100);
    assert_eq!(app.send(&unknown).0, 429);
    assert_eq!(app.send(&large).0, 429);
}

#[test]
fn a_log_entry_has_one_small_budget() {
    let mut app = App::new();
    let big = "h".repeat(3000);
    let mut request = app.signed("POST", GENERATE, b"{}");
    request.method = "M".repeat(3000);
    for _ in 0..32 {
        request.headers.push(&big, big.clone());
    }
    app.send(&request);
    let view = app.view();
    let entry = view.requests.last().unwrap();
    assert!(entry.method.len() <= 64);
    assert!(entry.headers.iter().all(|(n, _)| n.len() <= 64));
    let size: usize = entry.headers.iter().map(|(n, v)| n.len() + v.len()).sum();
    assert!(size <= 8192, "{size}");
}

#[test]
fn only_known_headers_are_logged() {
    let mut app = App::new();
    let mut request = app.signed("POST", GENERATE, b"{}");
    for name in ["Proxy-Authorization", "Cookie", "X-Api-Key"] {
        request.headers.push(name, "own-credential");
    }
    app.send(&request);
    let view = serde_json::to_string(&app.view()).unwrap();
    assert!(!view.contains("own-credential"), "{view}");
    assert!(view.contains("X-Api-Key"));
    assert!(!format!("{:?}", request.headers).contains("own-credential"));
}

#[test]
fn commands_and_deliveries_have_limits() {
    let mut config = config();
    config.limits.requests_per_minute = 20;
    let mut app = App::with(config);
    let reference = created(&mut app);
    let mut sent = 0;
    let mut refused = 0;
    for _ in 0..1000 {
        match run(&mut app, "notify", &reference, Fault::Concurrent) {
            Ok(_) => sent += app.due().len(),
            Err(_) => refused += 1,
        }
    }
    assert_eq!(refused, 980);
    assert!(sent <= 50, "{sent}");
}

#[test]
fn a_forced_delay_has_a_maximum() {
    let mut app = App::new();
    let reply = Some(NextReply::Timeout { delay_ms: u64::MAX });
    let refused = app.command(Command::NextReply { reply });
    assert!(matches!(refused, Err(CommandError::Invalid(_))));
}

#[test]
fn a_refused_signature_shows_the_string_to_sign() {
    let mut app = App::new();
    let mut request = app.signed("POST", GENERATE, b"{}");
    request.headers.0[3].1 = "AAAA".into();
    let (_, reply) = app.send(&request);
    let shown = reply["additionalInfo"]["stringToSign"].as_str().unwrap();
    let start = format!("POST:{GENERATE}:[hidden]:");
    assert!(shown.starts_with(&start), "{shown}");

    let mut request = token_request("{}");
    request.headers.0[3].1 = "AAAA".into();
    let (_, reply) = app.send(&request);
    let expected = format!("{CLIENT_ID}|{TIMESTAMP}");
    assert_eq!(reply["additionalInfo"]["stringToSign"], expected.as_str());
}

#[test]
fn settings_can_change_and_the_state_stays() {
    let mut config = config();
    config.callback_base_url = None;
    let mut app = App::with(config);
    let reference = created(&mut app);
    app.sandbox = serde_json::from_str(&serde_json::to_string(&app.sandbox).unwrap()).unwrap();
    assert_eq!(app.sandbox.config().client_secret, SECRET);

    let mut changed = app.sandbox.config().clone();
    changed.transfer_accept_status = 201;
    let refused = app.sandbox.set_config(changed.clone());
    assert_eq!(refused, Err(ConfigError::TransferStatus));
    assert_eq!(app.sandbox.config().transfer_accept_status, 202);

    changed.transfer_accept_status = 200;
    changed.callback_base_url = Some("http://localhost:4000".into());
    app.sandbox.set_config(changed).unwrap();
    app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }))
        .unwrap();
    assert!(app.due()[0].url.starts_with("http://localhost:4000/"));
}

#[test]
fn only_allowed_hosts_are_targets() {
    let mut config = config();
    for url in [
        "http://127.0.0.1:3000/notify",
        "https://LOCALHOST/notify",
        "http://[::1]:8/x",
    ] {
        assert!(config.allows_target(url), "{url}");
    }
    for url in [
        "https://someone-else.example/notify",
        "http://127.0.0.1.example/x",
        "http://[::1].example/x",
        "http://localhost:80@someone.example/x",
        "http://localhost:80.example/x",
        "ftp://localhost/x",
    ] {
        assert!(!config.allows_target(url), "{url}");
    }
    config.allowed_callback_hosts = vec!["shop.example".into()];
    assert!(config.allows_target("https://shop.example/notify"));
    assert!(!config.allows_target("http://127.0.0.1/x"));
}

/// Every list of the hosted limits, filled with long and awkward values.
#[test]
fn a_full_hosted_state_fits_in_two_megabytes() {
    let mut config = config();
    config.limits = Limits::hosted();
    let limits = config.limits.clone();
    config.callback_base_url = Some(format!("http://127.0.0.1:3000/{}", "u".repeat(1900)));
    let mut app = App::with(config);
    // Six bytes each once written as JSON.
    let awkward = |length: usize| "\u{1}".repeat(length);
    let headers = |request: &mut Request| {
        for _ in 0..32 {
            request.headers.push(&awkward(64), awkward(2048));
        }
    };
    let call = |app: &mut App, path: &str, body: Value| {
        app.now += 1_000;
        let mut request = app.signed("POST", path, body.to_string().as_bytes());
        headers(&mut request);
        let (status, reply) = app.send(&request);
        assert_eq!(status, 200, "{reply}");
        reply
    };
    for _ in 0..limits.max_tokens {
        app.now += 1_000;
        app.fetch_token();
    }
    app.token = app.fetch_token();
    for number in 0..limits.max_payments {
        let partner = format!("{number:04}{}", awkward(60));
        let order = json!({
            "partnerReferenceNo": partner,
            "amount": money("10000.00"),
            "storeId": awkward(64),
            "additionalInfo": { "padding": awkward(5000) },
        });
        let reply = call(&mut app, GENERATE, order);
        let reference = reply["referenceNo"].as_str().unwrap();
        app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }))
            .unwrap();
        for refund in 0..limits.max_refunds {
            let body = json!({
                "originalPartnerReferenceNo": partner,
                "partnerRefundNo": format!("{number:04}{refund:04}{}", awkward(56)),
                "refundAmount": money("1.00"),
                "reason": awkward(256),
            });
            call(&mut app, "/v1.0/qr/qr-mpm-refund", body);
        }
    }
    // E-wallet payments with both addresses as long as allowed.
    for number in 0..limits.max_payments {
        let partner = format!("d{number:04}{}", awkward(59));
        // A quote takes two bytes in JSON; only the return address may hold more.
        let order = json!({
            "partnerReferenceNo": partner,
            "amount": money("10000.00"),
            "externalStoreId": awkward(64),
            "urlParams": [
                { "url": awkward(512), "type": "PAY_RETURN", "isDeeplink": "N" },
                {
                    "url": format!("http://127.0.0.1/{}", "\"".repeat(495)),
                    "type": "PAY_NOTIFY",
                    "isDeeplink": "N",
                },
            ],
        });
        let reply = call(&mut app, "/v1.0/debit/payment-host-to-host", order);
        let reference = reply["referenceNo"].as_str().unwrap();
        app.json_command(
            json!({ "type": "debit", "action": "approve", "reference_no": reference }),
        )
        .unwrap();
        for refund in 0..limits.max_refunds {
            let body = json!({
                "originalPartnerReferenceNo": partner,
                "partnerRefundNo": format!("d{number:04}{refund:04}{}", awkward(55)),
                "refundAmount": money("1.00"),
            });
            call(&mut app, "/v1.0/debit/refund", body);
        }
    }
    // Virtual accounts paid many times, with bills as large as are kept.
    for number in 0..limits.max_payments {
        let order = json!({
            "partnerServiceId": "12345",
            "customerNo": format!("{number:020}"),
            "virtualAccountName": awkward(255),
            "virtualAccountEmail": awkward(255),
            "virtualAccountPhone": awkward(30),
            "trxId": format!("{number:04}{}", awkward(60)),
            "totalAmount": money("1.00"),
            "virtualAccountTrxType": "N",
            "billDetails": [{ "p": awkward(670) }],
        });
        let reply = call(&mut app, "/v1.0/transfer-va/create-va", order);
        assert_eq!(reply["responseCode"], "2002700");
        let payments = app.view().payments;
        let account = payments.iter().rfind(|p| p.product == Product::Va).unwrap();
        let reference = account.reference_no.clone();
        for _ in 0..limits.max_refunds {
            app.now += 1_000;
            app.json_command(json!({ "type": "va", "action": "pay", "reference_no": reference }))
                .unwrap();
        }
    }
    // Transfers with every stored text as long as allowed. A transfer to an
    // even number is kept.
    for number in 0..limits.max_payments {
        let order = json!({
            "partnerReferenceNo": format!("t{number:04}{}", awkward(59)),
            "amount": money("10000.00"),
            "beneficiaryAccountName": awkward(100),
            "beneficiaryAccountNo": format!("{}0", awkward(33)),
            "beneficiaryBankCode": awkward(11),
            "sourceAccountNo": awkward(19),
            "transactionDate": "2026-01-15T10:00:00+07:00",
        });
        app.now += 1_000;
        let mut request = app.signed(
            "POST",
            "/v1.0/transfer-interbank",
            order.to_string().as_bytes(),
        );
        headers(&mut request);
        let (status, reply) = app.send(&request);
        assert_eq!(status, 202, "{reply}");
    }
    // Answer some calls with long text, then leave the rest in flight.
    for _ in 0..limits.max_log {
        app.now += 1_000;
        for delivery in app.due() {
            app.answer(delivery.id, 500, Value::String(awkward(5000)));
        }
    }
    app.now += 60_000;
    app.due();
    let view = app.view();
    assert_eq!(view.payments.len(), 4 * limits.max_payments);
    assert_eq!(view.requests.len(), limits.max_log);
    assert_eq!(view.callbacks.len(), limits.max_log);
    assert_eq!(view.waiting_callbacks, limits.max_queue);
    // The list of `X-EXTERNAL-ID` values is the one not full: add its worst.
    let missing = limits.max_external_ids - limits.max_payments * (2 * limits.max_refunds + 4);
    let size = serde_json::to_string(&app.sandbox).unwrap().len() + missing * 160;
    println!("hosted state: {size}");
    assert!(size < 2_000_000, "{size}");
}

#[test]
fn settings_at_their_limits() {
    let good: [fn(&mut Config); 4] = [
        |c| c.client_id = "c".repeat(36),
        |c| c.limits.retry_seconds = vec![1; 20],
        |c| c.limits.retry_seconds = Vec::new(),
        |c| c.public_url = format!("http://h/{}", "a".repeat(2048 - 9)),
    ];
    for change in good {
        let mut config = config();
        change(&mut config);
        Sandbox::new(config).unwrap();
    }
    let bad: [fn(&mut Config); 11] = [
        |c| c.client_id = "c".repeat(37),
        |c| c.client_id = "a b".into(),
        |c| c.limits.max_body = 0,
        |c| c.limits.requests_per_minute = 0,
        |c| c.limits.callbacks_per_minute = 0,
        |c| c.limits.max_amount = 0,
        |c| c.public_url = format!("http://h/{}", "a".repeat(2048 - 8)),
        |c| c.public_url = "http://h/a b".into(),
        |c| c.public_url = "http://h/a#b".into(),
        |c| c.public_url = "http://user@h".into(),
        |c| c.public_url = "http://h:8x".into(),
    ];
    for (number, change) in bad.into_iter().enumerate() {
        let mut config = config();
        change(&mut config);
        let refused = Sandbox::new(config).unwrap_err();
        assert!(!refused.to_string().is_empty(), "{number}");
    }
    for url in ["http://", "http://:80/x", "http://h?x=1"] {
        assert_eq!(url_path(url), None, "{url}");
    }
}

#[test]
fn the_hosted_limits() {
    let hosted = Limits {
        max_body: 64 * 1024,
        max_payments: 25,
        max_refunds: 5,
        max_log: 25,
        max_queue: 25,
        max_flights: 10,
        max_tokens: 10,
        max_external_ids: 1000,
        requests_per_minute: 120,
        callbacks_per_minute: 60,
        max_amount: 1_000_000_000,
        retry_seconds: vec![120, 600, 1800, 5400, 12_600],
    };
    assert_eq!(Limits::hosted(), hosted);
}

#[test]
fn commands_at_their_limits() {
    let mut app = App::new();
    let next =
        |app: &mut App, reply: NextReply| app.command(Command::NextReply { reply: Some(reply) });
    for (status, case, ok) in [
        (399, 0, false),
        (400, 99, true),
        (599, 0, true),
        (600, 0, false),
        (500, 100, false),
    ] {
        let done = next(&mut app, NextReply::Error { status, case });
        assert_eq!(done.is_ok(), ok, "{status} {case}");
    }
    assert!(next(&mut app, NextReply::Timeout { delay_ms: 60_000 }).is_ok());
    let refused = next(&mut app, NextReply::Timeout { delay_ms: 60_001 }).unwrap_err();
    assert!(refused.to_string().contains("60000"), "{refused}");

    let ten_years = 10 * 365 * 86_400;
    app.command(Command::AdvanceClock { seconds: ten_years })
        .unwrap();
    assert!(app.command(Command::AdvanceClock { seconds: 1 }).is_err());
    assert_eq!(app.view().offset_seconds, ten_years);
}

#[test]
fn the_shown_time_is_the_time_in_jakarta() {
    assert_eq!(timestamp(NOW), TIMESTAMP);
    assert_eq!(timestamp(0), "1970-01-01T07:00:00+07:00");
    for (millis, text) in [
        (951_843_599_000, "2000-02-29T23:59:59+07:00"),
        (951_843_600_000, "2000-03-01T00:00:00+07:00"),
        (u64::MAX, "9999-12-31T23:59:59+07:00"),
    ] {
        assert_eq!(timestamp(millis), text);
    }
}

proptest! {
    #[test]
    fn every_shown_time_reads_back(seconds in 0u64..253_402_275_599) {
        let read = latih_core::unix_seconds(&timestamp(seconds * 1000));
        prop_assert_eq!(read, Some(seconds as i64));
    }
}

#[test]
fn an_external_id_stays_used_for_the_whole_day() {
    let mut app = App::new();
    let request = app.signed("POST", GENERATE, b"{}");
    app.send(&request);
    // Hours later the same day, with a new token.
    app.command(Command::AdvanceClock { seconds: 13 * 3600 })
        .unwrap();
    app.token = app.fetch_token();
    let mut again = app.signed("POST", GENERATE, b"{}");
    again.headers.0[5].1 = request.headers.get("X-EXTERNAL-ID").unwrap().into();
    assert_eq!(app.send(&again).1["responseCode"], "4094700");
}

#[test]
fn the_rate_limit_is_for_a_whole_minute() {
    let mut config = config();
    config.limits.requests_per_minute = 2;
    let mut app = App::with(config);
    let request = app.signed("POST", "/x", b"{}");
    assert_eq!(app.send(&request).0, 404);
    app.now += 1_001;
    assert_eq!(app.send(&request).0, 429);
    // The token request is told in its own service code.
    let token = token_request(r#"{"grantType":"client_credentials"}"#);
    assert_eq!(app.send(&token).1["responseCode"], "4297300");
    app.now += 60_000;
    assert_eq!(app.send(&request).0, 404);
}

#[test]
fn a_body_of_the_largest_size_is_read() {
    let mut config = config();
    config.limits.max_body = 2000;
    let mut app = App::with(config);
    let mut body = json!({ "partnerReferenceNo": "a", "amount": money("1.00") }).to_string();
    body.push_str(&" ".repeat(2000 - body.len()));
    let request = app.signed("POST", GENERATE, body.as_bytes());
    assert_eq!(app.send(&request).1["responseCode"], "2004700");
    assert_eq!(app.view().requests.last().unwrap().body, body);
}

#[test]
fn every_refusal_has_its_message() {
    let mut app = App::new();
    for (status, case, message) in [
        (400, 0, "Bad request"),
        (400, 1, "Invalid field format"),
        (400, 2, "Invalid mandatory field"),
        (401, 0, "Unauthorized"),
        (401, 1, "Invalid token"),
        (403, 0, "Transaction expired"),
        (403, 2, "Exceeds transaction amount limit"),
        (403, 14, "Insufficient funds"),
        (403, 15, "Transaction not permitted"),
        (403, 18, "Inactive account"),
        (404, 0, "Invalid transaction status"),
        (404, 1, "Transaction not found"),
        (404, 8, "Invalid merchant"),
        (404, 11, "Invalid account"),
        (404, 12, "Invalid bill or virtual account"),
        (404, 13, "Invalid amount"),
        (404, 14, "Paid bill"),
        (404, 16, "Partner not found"),
        (404, 18, "Inconsistent request"),
        (404, 19, "Invalid bill or virtual account"),
        (404, 99, "Not found"),
        (405, 1, "Requested operation is not allowed"),
        (409, 0, "Conflict"),
        (409, 1, "Duplicate partnerReferenceNo"),
        (429, 0, "Too many requests"),
        (500, 0, "General error"),
        (500, 1, "Internal server error"),
        (500, 2, "External server error"),
        (504, 0, "Timeout"),
        (502, 0, "Error"),
    ] {
        let reply = Some(NextReply::Error { status, case });
        app.command(Command::NextReply { reply }).unwrap();
        let (code, body) = app.post(GENERATE, json!({}));
        assert_eq!(code, format!("{status}47{case:02}"));
        assert_eq!(body["responseMessage"], message, "{code}");
    }
    let made = json!({ "partnerReferenceNo": "a", "amount": money("1.00") });
    assert_eq!(app.post(GENERATE, made).1["responseMessage"], "Successful");
    let reply = Some(NextReply::Pending);
    app.command(Command::NextReply { reply }).unwrap();
    let made = json!({ "partnerReferenceNo": "b", "amount": money("1.00") });
    let (_, body) = app.post(GENERATE, made);
    assert_eq!(body["responseMessage"], "Request in progress");
}

#[test]
fn requests_from_a_web_page_are_refused() {
    let mut app = App::new();
    for (origin, status) in [
        ("https://shop.example", 401),
        ("null", 401),
        // The SNAP header of the same name is no web origin (A25).
        ("www.shop.example", 200),
    ] {
        let body = json!({ "partnerReferenceNo": origin, "amount": money("1.00") });
        let mut request = app.signed("POST", GENERATE, body.to_string().as_bytes());
        request.headers.push("Origin", origin);
        assert_eq!(app.send(&request).0, status, "{origin}");
    }
}

#[test]
fn each_header_mistake_has_its_code() {
    let mut app = App::new();
    let body = json!({ "partnerReferenceNo": "a", "amount": money("1.00") }).to_string();
    let mut with = |name: &str, value: Option<&str>| {
        let mut request = app.signed("POST", GENERATE, body.as_bytes());
        request.headers.0.retain(|(n, _)| n != name);
        if let Some(value) = value {
            request.headers.push(name, value);
        }
        app.send(&request).1["responseCode"].clone()
    };
    let long = "p".repeat(37);
    assert_eq!(with("X-PARTNER-ID", Some(&long)), "4004701");
    assert_eq!(with("X-PARTNER-ID", Some("p\u{e9}")), "4004701");
    assert_eq!(with("CHANNEL-ID", None), "4004702");
    assert_eq!(with("X-SIGNATURE", None), "4004702");
    assert_eq!(with("X-TIMESTAMP", Some("today")), "4004701");
    assert_eq!(with("Authorization", Some("Basic abc")), "4014701");

    let mut cut = app.signed("POST", GENERATE, b"{}");
    cut.body = b"{\"a".to_vec();
    assert_eq!(app.send(&cut).1["responseCode"], "4004700");

    let empty = json!({ "partnerReferenceNo": "", "amount": money("1.00") });
    assert_eq!(app.post(GENERATE, empty).0, "4004702");

    let token = |remove: &str, value: Option<&str>| {
        let mut request = token_request(r#"{"grantType":"client_credentials"}"#);
        request.headers.0.retain(|(n, _)| n != remove);
        if let Some(value) = value {
            request.headers.push(remove, value);
        }
        request
    };
    for (request, code) in [
        (token("X-SIGNATURE", None), "4007302"),
        (token("X-TIMESTAMP", None), "4007302"),
        (token("X-TIMESTAMP", Some("today")), "4007301"),
        (token("X-CLIENT-KEY", None), "4007302"),
    ] {
        assert_eq!(app.send(&request).1["responseCode"], code);
    }
}

#[test]
fn the_log_shows_what_was_said() {
    let mut app = App::new();
    let body = json!({ "partnerReferenceNo": "a", "amount": money("1.00") }).to_string();
    let request = app.signed("POST", GENERATE, body.as_bytes());
    let response = app.sandbox.handle(&request, app.now);
    let entry = app.view().requests.pop().unwrap();
    assert_eq!(
        (entry.method.as_str(), entry.path.as_str()),
        ("POST", GENERATE)
    );
    assert_eq!(entry.body, body);
    assert_eq!(entry.reply.as_bytes(), response.body);

    let reference = app.view().payments[0].reference_no.clone();
    run(&mut app, "pay", &reference, Fault::Late).unwrap();
    app.now += 60_000;
    let due = app.due();
    app.answer(due[0].id, 500, json!({ "why": "boom" }));
    assert_eq!(app.view().callbacks[0].answer, r#"{"why":"boom"}"#);
}

/// The log is cut by its size as JSON, where a quote takes two bytes and a
/// control character six.
#[test]
fn a_log_is_cut_to_2048_bytes_of_json() {
    let mut app = App::new();
    for (text, kept) in [
        ("a".repeat(2048), 2048),
        ("a".repeat(2049), 2048),
        ("\"".repeat(2000), 1024),
        ("\\".repeat(2000), 1024),
        ("\u{1}".repeat(2000), 341),
    ] {
        let request = app.signed("POST", "/x", text.as_bytes());
        app.send(&request);
        assert_eq!(app.view().requests.pop().unwrap().body.len(), kept);
    }
    // A secret that the cut would split does not show in part.
    for before in [2000, 2030, 2047] {
        let text = format!("{}{SECRET}{}", "a".repeat(before), "a".repeat(100));
        let request = app.signed("POST", "/x", text.as_bytes());
        app.send(&request);
        let shown = app.view().requests.pop().unwrap().body;
        assert!(!shown.contains("test-client"), "{before}: {shown}");
    }
    // Hiding the earlier ones shortens the text and brings the end into view.
    let text = format!("{}{}", SECRET.repeat(75), "a".repeat(100));
    let request = app.signed("POST", "/x", text.as_bytes());
    app.send(&request);
    let shown = app.view().requests.pop().unwrap().body;
    assert!(!shown.contains("test-client"), "{shown}");
    // A letter of two bytes is not cut in half.
    let text = format!("{}\u{e9}", "a".repeat(2047));
    let request = app.signed("POST", "/x", text.as_bytes());
    app.send(&request);
    assert_eq!(app.view().requests.pop().unwrap().body.len(), 2047);
}

#[test]
fn logged_headers_share_one_budget() {
    let mut app = App::new();
    let mut request = app.signed("POST", "/x", b"{}");
    for _ in 0..20 {
        request.headers.push("X-CLIENT-KEY", "v".repeat(2000));
    }
    app.send(&request);
    let entry = app.view().requests.pop().unwrap();
    let size: usize = entry.headers.iter().map(|(n, v)| n.len() + v.len()).sum();
    assert!((4000..=8192).contains(&size), "{size}");
}

#[test]
fn a_va_name_holds_no_secret_on_the_screen() {
    let mut app = App::new();
    let body = json!({
        "partnerServiceId": "   12345", "trxId": "t",
        "virtualAccountName": SECRET,
        "billDetails": [{ "billName": APP_PRIVATE }],
    });
    let (code, reply) = app.post("/v1.0/transfer-va/create-va", body);
    assert_eq!(code, "2002700", "{reply}");
    let view = serde_json::to_string(&app.view().payments).unwrap();
    for hidden in [SECRET, "-----BEGIN"] {
        assert!(!view.contains(hidden), "{view}");
    }
}

/// An HMAC sandbox with a paid QR, and the token request that is now due.
fn asking_for_a_token(config: Config) -> (App, Delivery) {
    let mut app = App::with(config);
    pay(&mut app);
    let due = app.due().remove(0);
    assert!(due.url.ends_with("/v1.0/access-token/b2b"), "{}", due.url);
    (app, due)
}

#[test]
fn only_a_usable_token_from_the_app_is_taken() {
    let long = "t".repeat(2049);
    for (status, token) in [
        (200, ""),
        (200, "two words"),
        (200, long.as_str()),
        (401, "token"),
        (301, "token"),
    ] {
        let (mut app, asked) = asking_for_a_token(hmac_config());
        app.answer(asked.id, status, json!({ "accessToken": token }));
        assert!(app.due().is_empty(), "{status} {token}");
        let callbacks = app.view().callbacks;
        assert_eq!(callbacks[0].outcome, CallbackOutcome::Failed);
    }
    let (mut app, asked) = asking_for_a_token(hmac_config());
    let longest = "t".repeat(2048);
    app.answer(asked.id, 201, json!({ "accessToken": longest }));
    let bearer = format!("Bearer {longest}");
    assert_eq!(app.due()[0].headers.get("Authorization"), Some(&*bearer));
}

#[test]
fn the_apps_token_is_used_until_it_ends_or_is_refused() {
    let (mut app, asked) = asking_for_a_token(hmac_config());
    let token = json!({ "accessToken": "one", "expiresIn": 900 });
    app.answer(asked.id, 200, token);
    let mut due = app.due();
    // Neither a success, another 401, nor another status drops the token.
    for (status, code) in [(200, "2005200"), (500, "5005201"), (401, "4015200")] {
        app.answer(due[0].id, status, json!({ "responseCode": code }));
        app.now += 1_000;
        pay(&mut app);
        due = app.due();
        assert_eq!(
            due[0].headers.get("Authorization"),
            Some("Bearer one"),
            "{code}"
        );
    }
    app.answer(due[0].id, 401, json!({ "responseCode": "4015201" }));
    pay(&mut app);
    assert!(
        app.due()[0].url.ends_with("/b2b"),
        "a new token is asked for"
    );

    let (mut app, asked) = asking_for_a_token(hmac_config());
    let token = json!({ "accessToken": "two", "expiresIn": "900" });
    app.answer(asked.id, 200, token);
    app.due();
    app.command(Command::AdvanceClock { seconds: 899 }).unwrap();
    // The app's own token to Latih ends at about the same time.
    app.token = app.fetch_token();
    pay(&mut app);
    assert!(!app.due().iter().any(|d| d.url.ends_with("/b2b")));
    app.command(Command::AdvanceClock { seconds: 1 }).unwrap();
    app.token = app.fetch_token();
    pay(&mut app);
    assert!(app.due().iter().any(|d| d.url.ends_with("/b2b")));
}

/// The new address is another app, which must never see the old one's token.
#[test]
fn new_settings_drop_the_apps_token() {
    let (mut app, asked) = asking_for_a_token(hmac_config());
    app.answer(asked.id, 200, json!({ "accessToken": "old-app" }));
    let due = app.due();
    app.answer(due[0].id, 200, json!({ "responseCode": "2005200" }));
    let mut config = app.sandbox.config().clone();
    config.callback_base_url = Some("http://127.0.0.1:3999".into());
    app.sandbox.set_config(config).unwrap();
    pay(&mut app);
    let due = app.due();
    assert_eq!(due[0].url, "http://127.0.0.1:3999/v1.0/access-token/b2b");
    assert_eq!(due.len(), 1);
}

#[test]
fn the_apps_token_is_hidden_when_the_app_sends_it_back() {
    let (mut app, asked) = asking_for_a_token(hmac_config());
    app.answer(asked.id, 200, json!({ "accessToken": "their-token" }));
    let request = app.signed("POST", "/x", br#"{"echo":"their-token"}"#);
    app.send(&request);
    let body = app.view().requests.pop().unwrap().body;
    assert_eq!(body, r#"{"echo":"[hidden]"}"#);
}

#[test]
fn a_failed_token_request_fails_only_what_is_due() {
    let mut app = App::with(hmac_config());
    pay(&mut app);
    let reference = created(&mut app);
    run(&mut app, "pay", &reference, Fault::Late).unwrap();
    let asked = app.due().remove(0);
    app.answer(asked.id, 500, json!({}));
    let failed = app.view().callbacks;
    let failed = failed.iter().filter(|c| c.product.is_some());
    assert_eq!(failed.count(), 1);
}

#[test]
fn a_full_minute_of_callbacks_waits_for_the_next() {
    let mut config = config();
    config.limits.callbacks_per_minute = 1;
    let mut app = App::with(config);
    app.now += 1_000;
    pay(&mut app);
    pay(&mut app);
    let due = app.due();
    assert_eq!(due.len(), 1);
    app.answer(due[0].id, 200, json!({ "responseCode": "2005200" }));
    assert_eq!(app.sandbox.next_due(), Some(NOW + 60_000));
}
