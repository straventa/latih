mod common;

use common::*;
use latih_core::Verifier;
use latih_sandbox::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const STATUS: &str = "/v1.0/transfer-va/status";
const CREATE: &str = "/v1.0/transfer-va/create-va";
const UPDATE: &str = "/v1.0/transfer-va/update-va";
const UPDATE_STATUS: &str = "/v1.0/transfer-va/update-status";
const INQUIRY_VA: &str = "/v1.0/transfer-va/inquiry-va";
const DELETE: &str = "/v1.0/transfer-va/delete-va";
const PARTNER: &str = "   12345";

fn method(path: &str) -> &'static str {
    match path {
        UPDATE | UPDATE_STATUS => "PUT",
        DELETE => "DELETE",
        _ => "POST",
    }
}

fn call(app: &mut App, path: &str, body: Value) -> (String, Value) {
    let request = app.signed(method(path), path, body.to_string().as_bytes());
    let (status, body) = app.send(&request);
    let code = body["responseCode"].as_str().unwrap().to_string();
    assert!(code.starts_with(&status.to_string()), "{status} {code}");
    (code, body)
}

/// The three parts of a number, with `more` added.
fn number(customer: &str, more: Value) -> Value {
    let mut body = json!({
        "partnerServiceId": PARTNER,
        "customerNo": customer,
        "virtualAccountNo": format!("{PARTNER}{customer}"),
    });
    for (name, value) in more.as_object().unwrap() {
        body[name] = value.clone();
    }
    body
}

fn order(customer: &str, trx_id: &str, kind: &str, total: &str) -> Value {
    number(
        customer,
        json!({
            "virtualAccountName": "Budi",
            "trxId": trx_id,
            "totalAmount": money(total),
            "virtualAccountTrxType": kind,
        }),
    )
}

fn newest(app: &App) -> PaymentView {
    app.view().payments.last().unwrap().clone()
}

fn create(app: &mut App, body: Value) -> String {
    let (code, reply) = call(app, CREATE, body);
    assert_eq!(code, "2002700", "{reply}");
    newest(app).reference_no
}

fn status(app: &mut App, customer: &str) -> Value {
    let (code, body) = call(app, STATUS, number(customer, json!({})));
    assert_eq!(code, "2002600", "{body}");
    body["virtualAccountData"].clone()
}

fn va(app: &mut App, action: &str, reference: &str, more: Value) -> Result<Outcome, CommandError> {
    let mut command = json!({ "type": "va", "action": action, "reference_no": reference });
    for (name, value) in more.as_object().unwrap() {
        command[name] = value.clone();
    }
    app.json_command(command)
}

fn pay(app: &mut App, reference: &str, amount: Option<&str>) -> Result<Outcome, CommandError> {
    va(app, "pay", reference, json!({ "amount": amount }))
}

fn inquire(app: &mut App, customer: &str, more: Value) -> Result<String, CommandError> {
    let mut command = json!({
        "type": "va", "action": "inquire",
        "partner_service_id": "12345", "customer_no": customer,
    });
    for (name, value) in more.as_object().unwrap() {
        command[name] = value.clone();
    }
    let done = app.json_command(command)?;
    Ok(done.reference_no.unwrap())
}

/// The one call now due.
fn one(app: &mut App) -> Delivery {
    let mut due = app.due();
    assert_eq!(due.len(), 1, "{due:?}");
    due.remove(0)
}

fn flag(app: &mut App, delivery: &Delivery, code: &str, flag: Option<&str>) {
    let mut body = json!({ "responseCode": code, "virtualAccountData": {} });
    if let Some(flag) = flag {
        body["virtualAccountData"]["paymentFlagStatus"] = flag.into();
    }
    app.answer(delivery.id, code[..3].parse().unwrap(), body);
}

/// What the app answers to a bill inquiry.
fn bill(inquiry: &Delivery) -> Value {
    let asked = json_of(inquiry);
    json!({
        "responseCode": "2002400",
        "virtualAccountData": {
            "inquiryStatus": "00",
            "virtualAccountName": "Siti",
            "inquiryRequestId": asked["inquiryRequestId"],
            "totalAmount": money("25000.00"),
            "billDetails": [{ "billNo": "1", "billName": "water" }],
            "freeTexts": [{ "english": "thank you" }],
        },
    })
}

#[test]
fn a_payment_after_update_status_n_has_a_new_id() {
    let mut app = App::new();
    let reference = create(&mut app, order("001", "trx-1", "C", "10000.00"));
    pay(&mut app, &reference, None).unwrap();
    let first = json_of(&one(&mut app))["paymentRequestId"].clone();
    let taken_back = number("001", json!({ "trxId": "trx-1", "paidStatus": "N" }));
    let (code, reply) = call(&mut app, UPDATE_STATUS, taken_back);
    assert_eq!(code, "2002900", "{reply}");
    pay(&mut app, &reference, None).unwrap();
    let second = json_of(&one(&mut app))["paymentRequestId"].clone();
    assert_ne!(first, second);
}

#[test]
fn a_created_number_is_paid() {
    let mut app = App::new();
    let mut body = order("001", "trx-1", "C", "10000.00");
    body["billDetails"] = json!([{ "billNo": "7" }]);
    let (code, reply) = call(&mut app, CREATE, body);
    assert_eq!(code, "2002700");
    let data = &reply["virtualAccountData"];
    assert_eq!(data["virtualAccountNo"], "   12345001");
    assert_eq!(data["trxId"], "trx-1");
    assert_eq!(data["expiredDate"], "2026-01-16T10:00:00+07:00");
    let shown = newest(&app);
    assert_eq!(shown.status, "03");
    assert_eq!(shown.amount, Some(Money(1_000_000)));
    assert_eq!(shown.details["virtual_account_no"], "   12345001");
    assert_eq!(status(&mut app, "001")["paymentFlagStatus"], "03");

    let reference = shown.reference_no;
    assert!(pay(&mut app, &reference, Some("9999.00")).is_err());
    pay(&mut app, &reference, None).unwrap();
    let due = one(&mut app);
    assert_eq!(
        due.url,
        "http://127.0.0.1:3000/api/v1.0/transfer-va/payment"
    );
    let verifier = Verifier::rsa(PROVIDER_PUBLIC, None).unwrap();
    verify(&verifier, &due).unwrap();
    let notice = json_of(&due);
    assert_eq!(notice["partnerServiceId"], PARTNER);
    assert_eq!(notice["virtualAccountNo"], "   12345001");
    assert_eq!(notice["virtualAccountName"], "Budi");
    assert_eq!(notice["trxId"], "trx-1");
    assert_eq!(notice["paymentRequestId"], reference.as_str());
    assert_eq!(notice["paidAmount"], money("10000.00"));
    assert_eq!(notice["billDetails"][0]["billNo"], "7");
    flag(&mut app, &due, "2002500", Some("00"));
    assert_eq!(app.sandbox.next_due(), None);
    assert_eq!(app.view().callbacks[0].outcome, CallbackOutcome::Succeeded);

    let data = status(&mut app, "001");
    assert_eq!(data["paymentFlagStatus"], "00");
    assert_eq!(data["paymentRequestId"], reference.as_str());
    assert_eq!(data["paidAmount"], money("10000.00"));
    assert_eq!(data["trxDateTime"], TIMESTAMP);
    assert_eq!(newest(&app).status, "00");
    assert!(pay(&mut app, &reference, None).is_err());

    va(&mut app, "notify", &reference, json!({})).unwrap();
    assert_eq!(json_of(&one(&mut app)), notice);
}

#[test]
fn a_bill_is_asked_shown_and_paid() {
    let mut app = App::new();
    let reference = inquire(&mut app, "42", json!({})).unwrap();
    assert_eq!(newest(&app).status, "01");
    assert_eq!(newest(&app).amount, None);
    assert!(pay(&mut app, &reference, None).is_err(), "no bill yet");

    let due = one(&mut app);
    assert_eq!(
        due.url,
        "http://127.0.0.1:3000/api/v1.0/transfer-va/inquiry"
    );
    verify(&Verifier::rsa(PROVIDER_PUBLIC, None).unwrap(), &due).unwrap();
    let asked = json_of(&due);
    assert_eq!(asked["partnerServiceId"], PARTNER);
    assert_eq!(asked["virtualAccountNo"], "   1234542");
    assert_eq!(asked["inquiryRequestId"], reference.as_str());
    app.answer(due.id, 200, bill(&due));

    let shown = newest(&app);
    assert_eq!(shown.status, "03");
    assert_eq!(shown.amount, Some(Money(2_500_000)));
    assert_eq!(shown.details["name"], "Siti");
    assert_eq!(shown.details["bill_details"][0]["billName"], "water");
    assert!(app.due().is_empty(), "the bill is shown first");

    pay(&mut app, &reference, None).unwrap();
    let due = one(&mut app);
    let notice = json_of(&due);
    assert_eq!(notice["paymentRequestId"], reference.as_str());
    assert_eq!(notice["trxId"], Value::Null);
    assert_eq!(notice["paidAmount"], money("25000.00"));
    flag(&mut app, &due, "2002500", Some("00"));
    assert_eq!(newest(&app).status, "00");
    let data = status(&mut app, "42");
    assert_eq!(data["inquiryRequestId"], reference.as_str());
    assert_eq!(data["paymentFlagStatus"], "00");
}

#[test]
fn a_refused_bill_fails() {
    let mut app = App::new();
    let answers = [
        (
            200,
            json!({ "responseCode": "2002400", "virtualAccountData": {
                "inquiryStatus": "01", "inquiryReason": { "english": "no bill" } } }),
            "no bill",
        ),
        (
            200,
            json!({ "responseCode": "2002400", "virtualAccountData": {} }),
            "the app gave no bill",
        ),
        (
            404,
            json!({ "responseCode": "4042412" }),
            "the app gave no bill",
        ),
        (
            200,
            json!({ "responseCode": "2002400", "virtualAccountData": { "inquiryStatus": "00" } }),
            "the bill in the answer is not valid",
        ),
    ];
    for (http, answer, reason) in answers {
        inquire(&mut app, "1", json!({})).unwrap();
        let due = one(&mut app);
        app.answer(due.id, http, answer);
        assert_eq!(newest(&app).status, "06");
        assert_eq!(newest(&app).details["reason"], reason);
    }
    assert_eq!(app.sandbox.next_due(), None, "a bill is asked once");

    inquire(&mut app, "1", json!({})).unwrap();
    let due = one(&mut app);
    app.sandbox
        .delivered(due.id, DeliveryResult::Timeout, app.now);
    assert_eq!(newest(&app).status, "06");

    create(&mut app, order("2", "trx", "C", "1.00"));
    assert!(matches!(
        inquire(&mut app, "2", json!({})),
        Err(CommandError::NotAllowed(_))
    ));
    assert!(matches!(
        inquire(&mut app, "x", json!({})),
        Err(CommandError::Invalid(_))
    ));
}

#[test]
fn each_type_takes_its_amounts() {
    // Type, amounts refused, amounts taken, status after.
    let cases: [(&str, &[&str], &[&str], &str); 7] = [
        ("C", &["99.00", "101.00"], &["100.00"], "00"),
        ("O", &["0.00"], &["3.00"], "00"),
        ("I", &["101.00"], &["40.00", "60.00"], "00"),
        ("M", &["99.00"], &["150.00"], "00"),
        ("L", &["101.00"], &["50.00"], "00"),
        ("N", &["99.00"], &["100.00", "200.00"], "03"),
        ("X", &["101.00"], &["100.00", "100.00"], "03"),
    ];
    for (kind, refused, taken, end) in cases {
        let mut app = App::new();
        let reference = create(&mut app, order("1", "trx", kind, "100.00"));
        for amount in refused {
            assert!(
                pay(&mut app, &reference, Some(amount)).is_err(),
                "{kind} {amount}"
            );
        }
        let mut total = 0;
        for amount in taken {
            pay(&mut app, &reference, Some(amount)).unwrap();
            total += amount.replace('.', "").parse::<u64>().unwrap();
            let notice = json_of(&one(&mut app));
            assert_eq!(
                notice["cumulativePaymentAmount"],
                money(&format!("{}.{:02}", total / 100, total % 100))
            );
        }
        assert_eq!(newest(&app).status, end, "{kind}");
    }

    // An open number with no total needs an amount.
    let mut app = App::new();
    let open = number("9", json!({ "virtualAccountName": "a", "trxId": "open" }));
    let reference = create(&mut app, open);
    assert_eq!(newest(&app).amount, None);
    assert!(matches!(
        pay(&mut app, &reference, None),
        Err(CommandError::Invalid(_))
    ));
    pay(&mut app, &reference, Some("5.00")).unwrap();
}

#[test]
fn the_apps_flag_is_read() {
    let mut app = App::new();
    let first = create(&mut app, order("1", "a", "C", "1.00"));
    pay(&mut app, &first, None).unwrap();
    let due = one(&mut app);
    flag(&mut app, &due, "2002500", Some("01"));
    assert_eq!(newest(&app).status, "03", "the number can be paid again");
    assert_eq!(newest(&app).paid_at, None);
    assert_eq!(status(&mut app, "1")["paymentFlagStatus"], "01");
    pay(&mut app, &first, None).unwrap();
    let due = one(&mut app);
    assert_ne!(json_of(&due)["paymentRequestId"], first.as_str());

    // No flag is success with a warning; other codes say less.
    flag(&mut app, &due, "2002500", None);
    let shown = newest(&app);
    assert_eq!(shown.status, "00");
    assert_eq!(shown.details["payments"][1]["app_flag"], "00");
    assert!(shown.details["payments"][1]["warning"].is_string());
    for (code, expected) in [("2022500", "03"), ("4042518", "00")] {
        va(&mut app, "notify", &first, json!({})).unwrap();
        let due = one(&mut app);
        flag(&mut app, &due, code, None);
        let shown = newest(&app);
        assert_eq!(shown.details["payments"][1]["app_flag"], expected);
        assert_eq!(shown.details["payments"][1]["warning"], Value::Null);
        assert_eq!(shown.status, "00");
    }

    // A bill from the app cannot be paid again once rejected.
    let reference = inquire(&mut app, "2", json!({})).unwrap();
    let due = one(&mut app);
    app.answer(due.id, 200, bill(&due));
    pay(&mut app, &reference, None).unwrap();
    let due = one(&mut app);
    flag(&mut app, &due, "2022500", Some("01"));
    assert_eq!(newest(&app).status, "09");
    assert!(pay(&mut app, &reference, None).is_err());
}

#[test]
fn update_delete_and_status_from_the_app() {
    let mut app = App::new();
    create(&mut app, order("1", "a", "C", "1.00"));
    let trx = |more: Value| {
        let mut body = number("1", more);
        body["trxId"] = "a".into();
        body
    };
    let mut change = order("1", "a", "C", "2.00");
    change["virtualAccountName"] = "Wati".into();
    change["expiredDate"] = "2026-01-15T11:00:00+07:00".into();
    let (code, reply) = call(&mut app, UPDATE, change);
    assert_eq!(code, "2002800", "{reply}");
    let data = &reply["virtualAccountData"];
    assert_eq!(data["totalAmount"], money("2.00"));
    assert_eq!(data["lastUpdateDate"], TIMESTAMP);
    let (code, reply) = call(&mut app, INQUIRY_VA, trx(json!({})));
    assert_eq!(code, "2003000", "{reply}");
    assert_eq!(reply["virtualAccountData"]["virtualAccountName"], "Wati");
    assert_eq!(
        reply["virtualAccountData"]["expiredDate"],
        "2026-01-15T11:00:00+07:00"
    );

    let paid = |value: &str| trx(json!({ "paidStatus": value }));
    let (code, reply) = call(&mut app, UPDATE_STATUS, paid("Y"));
    assert_eq!(code, "2002900", "{reply}");
    assert_eq!(reply["virtualAccountData"]["paymentDate"], TIMESTAMP);
    assert_eq!(status(&mut app, "1")["paymentFlagStatus"], "00");
    assert!(app.due().is_empty(), "the app is not told what it said");
    assert_eq!(call(&mut app, UPDATE_STATUS, paid("Y")).0, "4042914");
    assert_eq!(call(&mut app, DELETE, trx(json!({}))).0, "4043114");
    assert_eq!(call(&mut app, UPDATE_STATUS, paid("N")).0, "2002900");
    assert_eq!(newest(&app).status, "03");
    assert_eq!(call(&mut app, UPDATE_STATUS, paid("x")).0, "4002901");

    let (code, reply) = call(&mut app, DELETE, number("1", json!({})));
    assert_eq!(code, "2003100", "{reply}");
    assert_eq!(reply["virtualAccountData"]["trxId"], "a");
    assert_eq!(newest(&app).status, "05");
    assert_eq!(call(&mut app, DELETE, trx(json!({}))).0, "4043112");
    assert_eq!(call(&mut app, STATUS, number("1", json!({}))).0, "4042601");
}

#[test]
fn numbers_are_made_checked_and_matched() {
    let mut app = App::new();
    let plain = json!({ "partnerServiceId": "12345", "virtualAccountName": "a", "trxId": "a" });
    let (code, reply) = call(&mut app, CREATE, plain);
    assert_eq!(code, "2002700", "{reply}");
    let data = &reply["virtualAccountData"];
    let customer = data["customerNo"].as_str().unwrap().to_string();
    assert_eq!(data["partnerServiceId"], "12345", "echoed as sent");
    assert_eq!(data["virtualAccountNo"], format!("{PARTNER}{customer}"));
    // Without the padding it is the same number (A11).
    let bare = json!({
        "partnerServiceId": "12345", "customerNo": customer,
        "virtualAccountNo": format!("12345{customer}"),
    });
    assert_eq!(call(&mut app, STATUS, bare).0, "2002600");

    create(&mut app, order("7", "b", "C", "1.00"));
    let same_number = order("7", "c", "C", "1.00");
    assert_eq!(call(&mut app, CREATE, same_number).0, "4092700");
    let mut wrong = order("8", "d", "C", "1.00");
    wrong["virtualAccountNo"] = "   123459".into();
    assert_eq!(call(&mut app, CREATE, wrong).0, "4002701");
    let mut long = order("8", "d", "C", "1.00");
    long["billDetails"] = json!(vec![json!({}); 25]);
    assert_eq!(call(&mut app, CREATE, long.clone()).0, "4002701");
    long["billDetails"] = json!([{ "additionalInfo": "a".repeat(5000) }]);
    assert_eq!(call(&mut app, CREATE, long).0, "4002701");
    let kind = order("8", "d", "Z", "1.00");
    assert_eq!(call(&mut app, CREATE, kind).0, "4002701");
}

#[test]
fn expiry() {
    let mut app = App::new();
    let mut short = order("1", "short", "C", "1.00");
    short["expiredDate"] = "2026-01-15T10:01:00+07:00".into();
    create(&mut app, short);
    let forced = create(&mut app, order("2", "forced", "C", "1.00"));
    va(&mut app, "expire", &forced, json!({})).unwrap();
    assert_eq!(newest(&app).status, "08");
    assert!(pay(&mut app, &forced, None).is_err());
    app.now += 60_000;
    assert_eq!(app.view().payments[0].status, "08");
    assert_eq!(status(&mut app, "1")["paymentFlagStatus"], "02");
    assert!(app.due().is_empty(), "expiry sends nothing");

    let mut past = order("3", "past", "C", "1.00");
    past["expiredDate"] = "2020-01-01T00:00:00Z".into();
    assert_eq!(call(&mut app, CREATE, past).0, "4002701");
}

const REFUSED: [Fault; 2] = [Fault::NotPaid, Fault::Reordered];

/// Every fault that changes what is sent, and how many calls it makes.
const FAULTS: [(Fault, usize); 11] = [
    (Fault::BadSignature, 1),
    (Fault::MissingSignature, 1),
    (Fault::EmptySignature, 1),
    (Fault::TamperedBody, 1),
    (Fault::WrongPath, 1),
    (Fault::WrongAmount, 1),
    (Fault::DuplicateSameId, 2),
    (Fault::DuplicateNewId, 2),
    (Fault::Concurrent, 5),
    (Fault::Late, 1),
    (Fault::Dropped, 0),
];

#[test]
fn payment_callback_faults() {
    let verifier = Verifier::rsa(PROVIDER_PUBLIC, None).unwrap();
    for (fault, calls) in FAULTS {
        let mut app = App::new();
        let reference = create(&mut app, order("1", "a", "C", "100.00"));
        // On an unpaid number the call claims a payment and changes nothing.
        va(&mut app, "notify", &reference, json!({ "fault": fault })).unwrap();
        app.now += 60_000;
        let due = app.due();
        assert_eq!(due.len(), calls, "{fault:?}");
        for delivery in &due {
            let signed = verify(&verifier, delivery).is_ok();
            let forged = matches!(
                fault,
                Fault::BadSignature
                    | Fault::MissingSignature
                    | Fault::EmptySignature
                    | Fault::TamperedBody
                    | Fault::WrongPath
            );
            assert_eq!(signed, !forged, "{fault:?}");
            if fault == Fault::WrongAmount {
                assert_eq!(json_of(delivery)["paidAmount"], money("101.00"));
            }
            flag(&mut app, delivery, "2002500", Some("00"));
        }
        assert_eq!(newest(&app).status, "03", "{fault:?}");
        pay(&mut app, &reference, None).unwrap();
        assert_eq!(newest(&app).status, "00", "{fault:?}");
    }
    let mut app = App::new();
    let reference = create(&mut app, order("1", "a", "C", "100.00"));
    for fault in REFUSED.into_iter().chain([Fault::ForgedToken]) {
        let refused = va(&mut app, "pay", &reference, json!({ "fault": fault }));
        assert!(
            matches!(refused, Err(CommandError::NotAllowed(_))),
            "{fault:?}"
        );
    }
    assert_eq!(newest(&app).status, "03", "a refused fault changes nothing");
    assert!(va(&mut app, "notify", &reference, json!({})).is_err());
}

#[test]
fn inquiry_faults() {
    for (fault, calls) in FAULTS {
        let mut app = App::new();
        let amount = Some("1.00");
        inquire(&mut app, "1", json!({ "fault": fault, "amount": amount })).unwrap();
        app.now += 60_000;
        let due = app.due();
        assert_eq!(due.len(), calls, "{fault:?}");
        for delivery in &due {
            app.answer(delivery.id, 200, bill(delivery));
        }
        // The app here takes any bill; a dropped call never reaches it.
        let expected = if calls == 0 { "06" } else { "03" };
        assert_eq!(newest(&app).status, expected, "{fault:?}");
    }
    let mut app = App::new();
    for fault in REFUSED {
        assert!(inquire(&mut app, "1", json!({ "fault": fault })).is_err());
    }
    let no_amount = json!({ "fault": Fault::WrongAmount });
    assert!(inquire(&mut app, "1", no_amount).is_err());
    assert!(app.view().payments.is_empty());
}

#[test]
fn a_forged_token_is_sent_in_hmac_mode() {
    let mut config = config();
    config.callback_signing = Signing::Hmac;
    let mut app = App::with(config);
    let reference = create(&mut app, order("1", "a", "C", "1.00"));
    va(
        &mut app,
        "pay",
        &reference,
        json!({ "fault": "forged_token" }),
    )
    .unwrap();
    assert!(one(&mut app).headers.get("Authorization").is_some());
}

#[test]
fn save_and_load() {
    let mut app = App::new();
    let created = create(&mut app, order("1", "a", "C", "1.00"));
    let asked = inquire(&mut app, "2", json!({})).unwrap();
    pay(&mut app, &created, None).unwrap();
    let due = app.due();
    let saved = serde_json::to_string(&app.sandbox).unwrap();
    app.sandbox = serde_json::from_str(&saved).unwrap();
    for delivery in &due {
        if json_of(delivery)["inquiryRequestId"] == asked.as_str() {
            app.answer(delivery.id, 200, bill(delivery));
        } else {
            flag(&mut app, delivery, "2002500", Some("00"));
        }
    }
    let payments = app.view().payments;
    assert_eq!(payments[0].status, "00");
    assert_eq!(payments[0].details["payments"][0]["app_flag"], "00");
    assert_eq!(payments[1].status, "03");
    assert_eq!(status(&mut app, "1")["paymentFlagStatus"], "00");
}

/// Delivers everything due to the demo app.
fn deliver(demo: &mut DemoApp, app: &mut App) {
    loop {
        let due = app.due();
        if due.is_empty() {
            return;
        }
        for delivery in due {
            let result = demo.answer(&delivery, app.now);
            app.sandbox.delivered(delivery.id, result, app.now);
        }
    }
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
        let created = demo.perform(&mut app.sandbox, &DemoAction::CreateVa { amount }, app.now);
        assert_eq!(created.status, 200, "{}", body_of(&created));
        let reference = newest(&app).reference_no;
        pay(&mut app, &reference, None).unwrap();
        deliver(&mut demo, &mut app);
        assert_eq!(newest(&app).status, "00");
        assert_eq!(newest(&app).details["payments"][0]["app_flag"], "00");
        let customer_no = body_of(&created)["virtualAccountData"]["customerNo"]
            .as_str()
            .unwrap()
            .into();
        let query = DemoAction::QueryVa { customer_no };
        let found = demo.perform(&mut app.sandbox, &query, app.now);
        assert_eq!(body_of(&found)["responseCode"], "2002600");

        let reference = inquire(&mut app, "77", json!({})).unwrap();
        deliver(&mut demo, &mut app);
        assert_eq!(newest(&app).status, "03", "{signing:?}");
        pay(&mut app, &reference, None).unwrap();
        deliver(&mut demo, &mut app);
        assert_eq!(newest(&app).status, "00");
        assert!(demo.orders().iter().all(|o| o.credits == 1), "{signing:?}");
        assert!(app
            .view()
            .callbacks
            .iter()
            .all(|c| c.outcome == CallbackOutcome::Succeeded));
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
    let mut app = App::with(config.clone());
    let trx = |customer: &str, id: &str| number(customer, json!({ "trxId": id }));
    create(&mut app, order("1", "pending", "C", "1.00"));
    let paid = create(&mut app, order("2", "paid", "C", "1.00"));
    pay(&mut app, &paid, None).unwrap();
    let late = create(&mut app, order("3", "late", "C", "1.00"));
    va(&mut app, "expire", &late, json!({})).unwrap();

    let update = |customer: &str, id: &str, total: &str| order(customer, id, "C", total);
    let mark = |customer: &str, id: &str| {
        let mut body = trx(customer, id);
        body["paidStatus"] = "Y".into();
        body
    };
    let other_order = order("5", "pending", "C", "1.00");
    // Path, service, a good request, and the refusals with a cause.
    type Case = (
        &'static str,
        &'static str,
        Value,
        Vec<(&'static str, Value)>,
    );
    let cases: Vec<Case> = vec![
        (
            STATUS,
            "26",
            number("1", json!({})),
            vec![
                ("4002601", number("1x", json!({}))),
                ("4002602", json!({})),
                ("4042601", number("99", json!({}))),
            ],
        ),
        (
            CREATE,
            "27",
            order("4", "new", "C", "1.00"),
            vec![
                ("4002701", order("5", "x", "C", "1")),
                ("4002702", json!({ "partnerServiceId": PARTNER })),
                ("4042713", order("5", "x", "C", "20000.01")),
                ("4042718", other_order),
                ("4092701", order("1", "pending", "C", "1.00")),
            ],
        ),
        (
            UPDATE,
            "28",
            update("1", "pending", "1.00"),
            vec![
                ("4002801", update("1", "pending", "1")),
                ("4002802", json!({})),
                ("4042812", update("1", "other", "1.00")),
                ("4042813", update("1", "pending", "0.00")),
                ("4042814", update("2", "paid", "1.00")),
                ("4042819", update("3", "late", "1.00")),
            ],
        ),
        (
            UPDATE_STATUS,
            "29",
            mark("1", "pending"),
            vec![
                ("4002901", trx("1x", "pending")),
                ("4002902", trx("1", "pending")),
                ("4042912", mark("9", "pending")),
                ("4042914", mark("2", "paid")),
                ("4042919", mark("3", "late")),
            ],
        ),
        (
            INQUIRY_VA,
            "30",
            trx("1", "pending"),
            vec![
                ("4003001", trx("1x", "pending")),
                ("4003002", json!({})),
                ("4043001", trx("1", "other")),
                ("4043012", trx("9", "pending")),
                ("4043019", trx("3", "late")),
            ],
        ),
        (
            DELETE,
            "31",
            trx("1", "pending"),
            vec![
                ("4003101", trx("1x", "pending")),
                ("4003102", json!({})),
                ("4043101", trx("1", "other")),
                ("4043112", trx("9", "pending")),
                ("4043114", trx("2", "paid")),
            ],
        ),
    ];

    for (path, service, good, natural) in cases {
        let mut seen = BTreeSet::new();
        for (expected, body) in natural {
            let (code, reply) = call(&mut app, path, body);
            assert_eq!(code, expected, "{reply}");
            seen.insert(code);
        }
        let code = |reply: (u16, Value)| reply.1["responseCode"].as_str().unwrap().to_string();
        let request = app.signed(method(path), path, b"[]");
        seen.insert(code(app.send(&request)));

        let good_token = std::mem::replace(&mut app.token, "unknown".into());
        seen.insert(call(&mut app, path, good.clone()).0);
        app.token = good_token;

        let mut request = app.signed(method(path), path, good.to_string().as_bytes());
        request.body.extend_from_slice(b"1");
        seen.insert(code(app.send(&request)));

        let request = app.signed(method(path), path, b"{}");
        app.send(&request);
        seen.insert(code(app.send(&request)));

        let mut limited = config.clone();
        limited.limits.requests_per_minute = 1;
        let mut limited = App::with(limited);
        seen.insert(call(&mut limited, path, good.clone()).0);

        // The rest has no rule that causes it: it is asked for.
        for code in documented(service).difference(&seen.clone()) {
            let reply = NextReply::Error {
                status: code[..3].parse().unwrap(),
                case: code[5..].parse().unwrap(),
            };
            app.command(Command::NextReply { reply: Some(reply) })
                .unwrap();
            assert_eq!(&call(&mut app, path, good.clone()).0, code);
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
    assert_eq!(
        call(&mut app, CREATE, order("1", "a", "C", "1.00")).0,
        "5042700"
    );
    assert_eq!(app.view().payments.len(), 1, "the work was done");
    set(&mut app, json!({ "kind": "pending" }));
    assert_eq!(call(&mut app, STATUS, number("1", json!({}))).0, "2022600");
}

#[test]
fn a_bill_at_its_limits() {
    let mut config = config();
    config.limits.max_amount = 2_000_000;
    let mut app = App::with(config);
    let create_with = |app: &mut App, body: Value| call(app, CREATE, body).0;

    // A total and no type is a closed amount.
    let mut body = order("001", "trx-1", "C", "20000.00");
    body.as_object_mut()
        .unwrap()
        .remove("virtualAccountTrxType");
    let reference = create(&mut app, body);
    assert!(pay(&mut app, &reference, Some("1.00")).is_err());
    pay(&mut app, &reference, None).unwrap();

    let over = order("002", "trx-2", "C", "20000.01");
    assert_eq!(create_with(&mut app, over), "4042713");
    let mut body = order("00a", "trx-3", "C", "1.00");
    assert_eq!(create_with(&mut app, body), "4002701");

    body = order("004", "trx-4", "O", "1.00");
    body.as_object_mut().unwrap().remove("totalAmount");
    let open = create(&mut app, body);
    assert!(pay(&mut app, &open, Some("20000.01")).is_err());
    pay(&mut app, &open, Some("20000.00")).unwrap();
}

#[test]
fn only_what_can_be_done_is_offered() {
    let mut app = App::new();
    let reference = create(&mut app, order("001", "trx-1", "C", "10000.00"));
    let actions = |app: &App| -> Vec<Value> {
        let actions = newest(app).actions;
        let named = actions.iter().map(|a| serde_json::to_value(a).unwrap());
        named.map(|a| a["action"].clone()).collect()
    };
    assert_eq!(actions(&app), ["pay", "expire"]);
    pay(&mut app, &reference, None).unwrap();
    assert_eq!(actions(&app), ["notify"]);
}

#[test]
fn a_part_paid_total_cannot_drop_to_what_was_paid() {
    let mut app = App::new();
    let reference = create(&mut app, order("001", "trx-1", "I", "10000.00"));
    pay(&mut app, &reference, Some("4000.00")).unwrap();
    for (total, code) in [("4000.00", "4042813"), ("4000.01", "2002800")] {
        let body = order("001", "trx-1", "I", total);
        assert_eq!(call(&mut app, UPDATE, body).0, code, "{total}");
    }
}

#[test]
fn status_finds_the_payment_it_is_asked_about() {
    let mut app = App::new();
    let first = create(&mut app, order("001", "trx-1", "N", "1.00"));
    pay(&mut app, &first, Some("2.00")).unwrap();
    let one_id = json_of(&one(&mut app))["paymentRequestId"].clone();
    app.now += 1_000;
    pay(&mut app, &first, Some("3.00")).unwrap();
    let two_id = json_of(&one(&mut app))["paymentRequestId"].clone();
    assert_ne!(one_id, two_id);
    let asked = |app: &mut App, more: Value| {
        let (code, body) = call(app, STATUS, number("001", more));
        (code, body["virtualAccountData"]["paymentRequestId"].clone())
    };
    for id in [&one_id, &two_id] {
        let found = asked(&mut app, json!({ "paymentRequestId": id }));
        assert_eq!(found, ("2002600".into(), id.clone()));
    }
    assert_eq!(asked(&mut app, json!({})).1, two_id);
    let unknown = asked(&mut app, json!({ "inquiryRequestId": "nothing" }));
    assert_eq!(unknown.0, "4042601");
    let other = number("002", json!({}));
    assert_eq!(call(&mut app, STATUS, other).0, "4042601");
}
