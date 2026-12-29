mod common;

use common::*;
use latih_core::Verifier;
use latih_sandbox::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const INTERNAL: &str = "/v1.0/account-inquiry-internal";
const EXTERNAL: &str = "/v1.0/account-inquiry-external";
const INTRABANK: &str = "/v1.0/transfer-intrabank";
const INTERBANK: &str = "/v1.0/transfer-interbank";
const STATUS: &str = "/v1.0/transfer/status";
const NOTIFY: &str = "/v1.0/transfer/notify";

const SOURCE: &str = "1000000000";
/// Exists and waits for a command.
const OPEN: &str = "2000000002";
const SUCCEEDS: &str = "8000000000";
const PENDING_THEN_SUCCESS: &str = "8000000002";
const PENDING_THEN_FAILED: &str = "8000000004";
const CLOSED: &str = "8000000006";
const NO_FUNDS: &str = "8000000008";
const TIMES_OUT: &str = "8000000010";
const INVALID: &str = "8000000001";

/// A good request for either transfer.
fn order(number: &str, beneficiary: &str) -> Value {
    json!({
        "partnerReferenceNo": number,
        "amount": money("10000.00"),
        "beneficiaryAccountName": "Budi",
        "beneficiaryAccountNo": beneficiary,
        "beneficiaryBankCode": "014",
        "sourceAccountNo": SOURCE,
        "transactionDate": TIMESTAMP,
        "customerReference": "c-1",
    })
}

fn create(app: &mut App, number: &str, beneficiary: &str) -> String {
    let (code, body) = app.post(INTRABANK, order(number, beneficiary));
    assert_eq!(code, "2021700", "{body}");
    body["referenceNo"].as_str().unwrap().into()
}

fn query(app: &mut App, reference: &str) -> Value {
    let (code, body) = app.post(
        STATUS,
        json!({ "originalReferenceNo": reference, "serviceCode": "17" }),
    );
    assert_eq!(code, "2003600", "{body}");
    body
}

fn status_of(app: &mut App, reference: &str) -> Value {
    query(app, reference)["latestTransactionStatus"].clone()
}

fn act(
    app: &mut App,
    action: &str,
    reference: &str,
    fault: Option<Fault>,
) -> Result<(), CommandError> {
    app.json_command(json!({
        "type": "transfer", "action": action, "reference_no": reference, "fault": fault,
    }))
    .map(|_| ())
}

fn outcome_of(delivery: &Delivery) -> Value {
    json_of(delivery)["additionalInfo"]["latestTransactionStatus"].clone()
}

#[test]
fn account_inquiries() {
    let mut app = App::new();
    let body = json!({ "partnerReferenceNo": "i-1", "beneficiaryAccountNo": OPEN });
    let (code, reply) = app.post(INTERNAL, body);
    assert_eq!(code, "2001500", "{reply}");
    assert_eq!(reply["partnerReferenceNo"], "i-1");
    assert_eq!(reply["beneficiaryAccountNo"], OPEN);
    assert_eq!(reply["beneficiaryAccountName"], "Latih Test Account");

    let body = json!({ "beneficiaryBankCode": "014", "beneficiaryAccountNo": OPEN });
    let (code, reply) = app.post(EXTERNAL, body);
    assert_eq!(code, "2001600", "{reply}");
    assert_eq!(reply["beneficiaryBankCode"], "014");
    assert_eq!(reply["beneficiaryBankName"], "LATIH TEST BANK");

    let table = [
        (SUCCEEDS, "2001500", "2001600"),
        (PENDING_THEN_SUCCESS, "2001500", "2001600"),
        (PENDING_THEN_FAILED, "2001500", "2001600"),
        (NO_FUNDS, "2001500", "2001600"),
        (TIMES_OUT, "2001500", "2001600"),
        (CLOSED, "4031518", "4041611"),
        (INVALID, "4041511", "4041611"),
        ("12345", "4041511", "4041611"),
        ("abc", "4041511", "4041611"),
    ];
    for (number, internal, external) in table {
        let body = json!({ "beneficiaryBankCode": "014", "beneficiaryAccountNo": number });
        assert_eq!(app.post(INTERNAL, body.clone()).0, internal, "{number}");
        assert_eq!(app.post(EXTERNAL, body).0, external, "{number}");
    }
    assert!(app.view().payments.is_empty());
}

#[test]
fn a_transfer_waits_for_a_command() {
    let mut app = App::new();
    let (code, reply) = app.post(INTERBANK, order("t-1", OPEN));
    assert_eq!(code, "2021800", "{reply}");
    assert_eq!(reply["beneficiaryBankCode"], "014");
    assert_eq!(reply["customerReference"], "c-1");
    assert_eq!(reply["transactionDate"], TIMESTAMP);
    let reference = reply["referenceNo"].as_str().unwrap().to_string();
    assert!(app.due().is_empty());

    let asked = json!({ "originalPartnerReferenceNo": "t-1", "serviceCode": "18" });
    let (code, status) = app.post(STATUS, asked);
    assert_eq!(code, "2003600", "{status}");
    assert_eq!(status["originalReferenceNo"], reference.as_str());
    assert_eq!(status["latestTransactionStatus"], "03");
    assert_eq!(status["beneficiaryBankCode"], "014");
    assert_eq!(status["sourceAccountNo"], SOURCE);
    assert_eq!(status["referenceNumber"], reference.as_str());
    let other = json!({ "originalReferenceNo": reference, "serviceCode": "17" });
    assert_eq!(app.post(STATUS, other).0, "4043601");

    act(&mut app, "complete", &reference, None).unwrap();
    let due = app.due();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].url, format!("http://127.0.0.1:3000/api{NOTIFY}"));
    verify(&Verifier::rsa(PROVIDER_PUBLIC, None).unwrap(), &due[0]).unwrap();
    let notice = json_of(&due[0]);
    assert_eq!(notice["originalReferenceNo"], reference.as_str());
    assert_eq!(notice["originalPartnerReferenceNo"], "t-1");
    assert_eq!(notice["responseCode"], "2000000");
    assert_eq!(notice["amount"], money("10000.00"));
    assert_eq!(notice["beneficiaryBankCode"], "014");
    assert_eq!(outcome_of(&due[0]), "00");

    assert!(act(&mut app, "complete", &reference, None).is_err());
    assert!(act(&mut app, "fail", &reference, None).is_err());
    let shown = &app.view().payments[0];
    assert_eq!(shown.status, "00");
    assert_eq!(shown.actions.len(), 1);
    assert_eq!(shown.details["beneficiary_account_no"], OPEN);
    assert_eq!(
        act(&mut app, "complete", "none", None),
        Err(CommandError::NotFound)
    );
}

#[test]
fn fail_is_reported_in_the_notice() {
    let mut app = App::new();
    let reference = create(&mut app, "t-1", OPEN);
    assert_eq!(app.view().payments[0].actions.len(), 3);
    act(&mut app, "fail", &reference, None).unwrap();
    let due = app.due();
    assert_eq!(json_of(&due[0])["responseCode"], "2000000");
    assert_eq!(outcome_of(&due[0]), "06");
    assert_eq!(status_of(&mut app, &reference), "06");
}

#[test]
fn test_accounts_choose_the_result() {
    let mut app = App::new();

    let done = create(&mut app, "success", SUCCEEDS);
    assert_eq!(outcome_of(&app.due()[0]), "00");
    assert_eq!(status_of(&mut app, &done), "00");

    for (number, account, end) in [
        ("later-ok", PENDING_THEN_SUCCESS, "00"),
        ("later-no", PENDING_THEN_FAILED, "06"),
    ] {
        let reference = create(&mut app, number, account);
        assert!(app.due().is_empty());
        assert_eq!(status_of(&mut app, &reference), "03");
        let due = app.due();
        assert_eq!(due.len(), 1);
        assert_eq!(outcome_of(&due[0]), end);
        assert_eq!(status_of(&mut app, &reference), end);
        assert!(app.due().is_empty(), "told once");
    }

    // A command comes first: the query changes nothing.
    let reference = create(&mut app, "by-hand", PENDING_THEN_SUCCESS);
    act(&mut app, "fail", &reference, None).unwrap();
    assert_eq!(app.due().len(), 1);
    assert_eq!(status_of(&mut app, &reference), "06");
    assert!(app.due().is_empty());

    let before = app.view().payments.len();
    for (account, code) in [
        (INVALID, "4041711"),
        (CLOSED, "4031718"),
        (NO_FUNDS, "4031714"),
    ] {
        assert_eq!(app.post(INTRABANK, order(account, account)).0, code);
    }
    assert_eq!(app.view().payments.len(), before);

    let body = order("slow", TIMES_OUT).to_string();
    let request = app.signed("POST", INTRABANK, body.as_bytes());
    let response = app.sandbox.handle(&request, app.now);
    assert_eq!((response.status, response.delay_ms), (504, 30_000));
    assert_eq!(body_of(&response)["responseCode"], "5041700");
    let asked = json!({ "originalPartnerReferenceNo": "slow", "serviceCode": "17" });
    assert_eq!(app.post(STATUS, asked).1["latestTransactionStatus"], "03");
    assert_eq!(app.post(INTRABANK, order("slow", TIMES_OUT)).0, "4091701");
    assert_eq!(app.post(INTRABANK, order("next", OPEN)).0, "2021700");
}

#[test]
fn the_accept_status_can_be_200() {
    let mut config = config();
    config.transfer_accept_status = 200;
    let mut app = App::with(config);
    assert_eq!(app.post(INTRABANK, order("a", OPEN)).0, "2001700");
    assert_eq!(app.post(INTERBANK, order("b", OPEN)).0, "2001800");
}

#[test]
fn faults_change_the_callback() {
    let mut config = config();
    config.callback_signing = Signing::Hmac;
    let mut app = App::with(config);
    let trusted = Verifier::hmac(SECRET, None).unwrap();
    let all = [
        Fault::BadSignature,
        Fault::MissingSignature,
        Fault::EmptySignature,
        Fault::TamperedBody,
        Fault::WrongPath,
        Fault::WrongAmount,
        Fault::NotPaid,
        Fault::DuplicateSameId,
        Fault::DuplicateNewId,
        Fault::Concurrent,
        Fault::Reordered,
        Fault::Dropped,
        Fault::Late,
        Fault::ForgedToken,
    ];
    for (index, fault) in all.into_iter().enumerate() {
        let reference = create(&mut app, &index.to_string(), OPEN);
        // A faulty notice about a pending transfer claims it succeeded.
        act(&mut app, "notify", &reference, Some(fault)).unwrap();
        app.now += 61_000;
        let mut sent = Vec::new();
        loop {
            let due = app.due();
            if due.is_empty() {
                break;
            }
            for delivery in due {
                if delivery.url.ends_with("/access-token/b2b") {
                    let token = json!({ "accessToken": "app-token", "expiresIn": "900" });
                    app.answer(delivery.id, 200, token);
                } else {
                    app.answer(delivery.id, 200, json!({}));
                    sent.push(delivery);
                }
            }
        }
        let expected = match fault {
            Fault::Dropped => 0,
            Fault::DuplicateSameId | Fault::DuplicateNewId | Fault::Reordered => 2,
            Fault::Concurrent => 5,
            _ => 1,
        };
        assert_eq!(sent.len(), expected, "{fault:?}");
        let Some(first) = sent.first() else { continue };
        let notice = json_of(first);
        match fault {
            Fault::BadSignature | Fault::TamperedBody | Fault::WrongPath => {
                assert!(verify(&trusted, first).is_err(), "{fault:?}")
            }
            Fault::MissingSignature => assert_eq!(first.headers.get("X-SIGNATURE"), None),
            Fault::EmptySignature => assert_eq!(first.headers.get("X-SIGNATURE"), Some("")),
            Fault::WrongAmount => assert_eq!(notice["amount"], money("10001.00")),
            Fault::NotPaid => assert_eq!(outcome_of(first), "06"),
            Fault::Reordered => assert_eq!(outcome_of(&sent[1]), "03"),
            _ => assert_eq!(outcome_of(first), "00"),
        }
        let status = app.view().payments.last().unwrap().status.clone();
        assert_eq!(status, "03", "a notice changes no transfer");
    }
}

#[test]
fn a_callback_is_retried_until_http_200() {
    let mut app = App::new();
    let reference = create(&mut app, "t-1", OPEN);
    act(&mut app, "complete", &reference, None).unwrap();
    let first = app.due().remove(0);
    app.answer(first.id, 500, json!({ "responseCode": "2000000" }));
    app.command(Command::AdvanceClock { seconds: 120 }).unwrap();
    let again = app.due().remove(0);
    assert_eq!(again.body, first.body);
    app.answer(again.id, 200, json!({}));
    app.command(Command::AdvanceClock { seconds: 3600 })
        .unwrap();
    assert!(app.due().is_empty());
    let last = app.view().callbacks.pop().unwrap();
    assert_eq!(last.outcome, CallbackOutcome::Succeeded);
}

#[test]
fn state_is_saved_and_loaded() {
    let mut app = App::new();
    let reference = create(&mut app, "t-1", PENDING_THEN_SUCCESS);
    app.sandbox = serde_json::from_str(&serde_json::to_string(&app.sandbox).unwrap()).unwrap();
    assert_eq!(
        app.post(INTRABANK, order("t-1", PENDING_THEN_SUCCESS)).0,
        "4091701"
    );
    assert_eq!(status_of(&mut app, &reference), "03");
    assert_eq!(status_of(&mut app, &reference), "00");
    assert_eq!(app.due().len(), 1);
    app.command(Command::Reset).unwrap();
    assert!(app.view().payments.is_empty());
}

/// The codes in the `Errors:` line of each service in the contracts.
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

/// `good` with one member replaced, or removed when `value` is null.
fn with(good: &Value, name: &str, value: Value) -> Value {
    let mut body = good.clone();
    body[name] = value;
    body
}

#[test]
fn every_error_code_is_reachable() {
    let mut config = config();
    config.limits.max_amount = 2_000_000;
    let mut app = App::with(config.clone());
    create(&mut app, "used", OPEN);

    let inquiry = json!({ "beneficiaryBankCode": "014", "beneficiaryAccountNo": OPEN });
    let new = order("new", OPEN);
    let asked = json!({ "originalPartnerReferenceNo": "used", "serviceCode": "17" });
    let account = |number| with(&new, "beneficiaryAccountNo", json!(number));
    // The same cases for both transfers.
    let transfer = |service: &str| {
        let code = |status: u16, case: &str| format!("{status}{service}{case}");
        vec![
            (code(400, "01"), with(&new, "amount", money("0.00"))),
            (
                code(400, "01"),
                with(&new, "transactionDate", json!("today")),
            ),
            (code(400, "02"), with(&new, "sourceAccountNo", Value::Null)),
            (code(403, "02"), with(&new, "amount", money("20000.01"))),
            (code(403, "14"), account(NO_FUNDS)),
            (code(403, "18"), account(CLOSED)),
            (code(404, "11"), account(INVALID)),
            (code(404, "18"), order("used", SUCCEEDS)),
            (
                code(504, "00"),
                with(&account(TIMES_OUT), "partnerReferenceNo", json!(service)),
            ),
        ]
    };
    let mut intrabank = transfer("17");
    // `used` was made as this request with another number.
    intrabank.push(("4091701".into(), order("used", OPEN)));
    let mut interbank = transfer("18");
    interbank.push(("4091801".into(), order("used", OPEN)));
    interbank.push((
        "4001802".into(),
        with(&new, "beneficiaryBankCode", Value::Null),
    ));
    let cases = [
        (
            INTERNAL,
            "15",
            inquiry.clone(),
            vec![
                ("4001501".into(), json!({ "beneficiaryAccountNo": 1 })),
                ("4001502".into(), json!({})),
                ("4031518".into(), json!({ "beneficiaryAccountNo": CLOSED })),
                ("4041511".into(), json!({ "beneficiaryAccountNo": INVALID })),
            ],
        ),
        (
            EXTERNAL,
            "16",
            inquiry,
            vec![
                (
                    "4001601".into(),
                    json!({ "beneficiaryBankCode": 1, "beneficiaryAccountNo": OPEN }),
                ),
                ("4001602".into(), json!({ "beneficiaryAccountNo": OPEN })),
                (
                    "4041611".into(),
                    json!({ "beneficiaryBankCode": "014", "beneficiaryAccountNo": INVALID }),
                ),
            ],
        ),
        (INTRABANK, "17", new.clone(), intrabank),
        (INTERBANK, "18", new.clone(), interbank),
        (
            STATUS,
            "36",
            asked,
            vec![
                (
                    "4003601".into(),
                    json!({ "originalReferenceNo": "x", "serviceCode": "47" }),
                ),
                ("4003602".into(), json!({ "serviceCode": "17" })),
                (
                    "4043601".into(),
                    json!({ "originalReferenceNo": "x", "serviceCode": "17" }),
                ),
            ],
        ),
    ];

    for (path, service, good, natural) in cases {
        let mut seen = BTreeSet::new();
        for (expected, body) in natural {
            // A repeat must be the very request that made `used`.
            let code = app.post(path, body.clone()).0;
            assert_eq!(code, expected, "{body}");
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
fn the_demo_app_is_credited_once_in_both_modes() {
    for signing in [Signing::Rsa, Signing::Hmac] {
        for fault in [None, Some(Fault::Concurrent), Some(Fault::DuplicateNewId)] {
            let mut config = config();
            config.callback_signing = signing;
            let mut sandbox = Sandbox::new(config).unwrap();
            let mut app = DemoApp::new(DemoConfig {
                client_id: CLIENT_ID.into(),
                client_secret: SECRET.into(),
                private_key: APP_PRIVATE.into(),
                provider_public_key: PROVIDER_PUBLIC.into(),
                callback_signing: signing,
            })
            .unwrap();
            let action = DemoAction::CreateTransfer {
                amount: "10000.00".into(),
            };
            let response = app.perform(&mut sandbox, &action, NOW);
            assert_eq!(response.status, 202, "{}", body_of(&response));
            let reference = body_of(&response)["referenceNo"]
                .as_str()
                .unwrap()
                .to_string();
            let command = json!({
                "type": "transfer", "action": "complete",
                "reference_no": reference, "fault": fault,
            });
            sandbox
                .command(serde_json::from_value(command).unwrap(), NOW)
                .unwrap();
            loop {
                let due = sandbox.take_due(NOW);
                if due.is_empty() {
                    break;
                }
                for delivery in due {
                    let result = app.answer(&delivery, NOW);
                    sandbox.delivered(delivery.id, result, NOW);
                }
            }
            assert_eq!(app.orders()[0].credits, 1, "{signing:?} {fault:?}");
            let callbacks = sandbox.view(NOW).callbacks;
            assert!(callbacks
                .iter()
                .all(|c| c.outcome == CallbackOutcome::Succeeded));
            let query = DemoAction::QueryTransfer {
                reference_no: reference,
            };
            let response = app.perform(&mut sandbox, &query, NOW);
            assert_eq!(body_of(&response)["latestTransactionStatus"], "00");
        }
    }
}

#[test]
fn the_largest_amount_is_sent() {
    let mut config = config();
    config.limits.max_amount = 1_000_000;
    let mut app = App::with(config);
    create(&mut app, "most", OPEN);
    let mut body = order("over", OPEN);
    body["amount"] = money("10000.01");
    assert_eq!(app.post(INTRABANK, body).0, "4031702");
}
