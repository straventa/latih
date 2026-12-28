//! The demo app against the sandbox, and the `curl` text of callbacks.

mod common;

use common::*;
use latih_sandbox::*;
use serde_json::{json, Value};

const NOTIFY: &str = "/v1.0/qr/qr-mpm-notify";

fn demo(signing: Signing) -> DemoApp {
    DemoApp::new(DemoConfig {
        client_id: CLIENT_ID.into(),
        client_secret: SECRET.into(),
        private_key: APP_PRIVATE.into(),
        provider_public_key: PROVIDER_PUBLIC.into(),
        callback_signing: signing,
    })
    .unwrap()
}

fn sandbox(signing: Signing) -> Sandbox {
    let mut config = config();
    config.callback_signing = signing;
    Sandbox::new(config).unwrap()
}

/// Creates a QR and returns its reference.
fn create(app: &mut DemoApp, sandbox: &mut Sandbox, now: Millis) -> String {
    let action = DemoAction::CreateQris {
        amount: "10000.00".into(),
    };
    let response = app.perform(sandbox, &action, now);
    assert_eq!(response.status, 200, "{}", body_of(&response));
    body_of(&response)["referenceNo"].as_str().unwrap().into()
}

fn pay(sandbox: &mut Sandbox, reference: &str, fault: Option<Fault>, now: Millis) {
    let command = json!({
        "type": "qris", "action": "pay", "reference_no": reference, "fault": fault,
    });
    sandbox
        .command(serde_json::from_value(command).unwrap(), now)
        .unwrap();
}

/// Delivers everything due, and returns the app's answers.
fn deliver(app: &mut DemoApp, sandbox: &mut Sandbox, now: Millis) -> Vec<Value> {
    let mut answers = Vec::new();
    loop {
        let due = sandbox.take_due(now);
        if due.is_empty() {
            return answers;
        }
        for delivery in due {
            let result = app.answer(&delivery, now);
            if let DeliveryResult::Answer { body, .. } = &result {
                answers.push(serde_json::from_slice(body).unwrap());
            }
            sandbox.delivered(delivery.id, result, now);
        }
    }
}

#[test]
fn a_payment_is_credited_once_in_both_modes() {
    for signing in [Signing::Rsa, Signing::Hmac] {
        for fault in [None, Some(Fault::Concurrent), Some(Fault::DuplicateNewId)] {
            let (mut app, mut sandbox) = (demo(signing), sandbox(signing));
            let reference = create(&mut app, &mut sandbox, NOW);
            pay(&mut sandbox, &reference, fault, NOW);
            let answers = deliver(&mut app, &mut sandbox, NOW);
            assert!(answers.iter().any(|a| a["responseCode"] == "2005200"));
            assert_eq!(app.orders()[0].credits, 1, "{signing:?} {fault:?}");
            let callbacks = sandbox.view(NOW).callbacks;
            assert!(callbacks
                .iter()
                .all(|c| c.outcome == CallbackOutcome::Succeeded));
        }
    }
}

#[test]
fn forged_and_wrong_callbacks_are_not_credited() {
    let faults = [
        (Fault::BadSignature, "4015200"),
        (Fault::MissingSignature, "4015200"),
        (Fault::TamperedBody, "4015200"),
        (Fault::WrongPath, "4015200"),
        (Fault::WrongAmount, "4045213"),
        (Fault::NotPaid, "2005200"),
        (Fault::ForgedToken, "4015201"),
    ];
    for (fault, code) in faults {
        let (mut app, mut sandbox) = (demo(Signing::Hmac), sandbox(Signing::Hmac));
        let reference = create(&mut app, &mut sandbox, NOW);
        pay(&mut sandbox, &reference, Some(fault), NOW);
        let answers = deliver(&mut app, &mut sandbox, NOW);
        assert_eq!(answers.last().unwrap()["responseCode"], code, "{fault:?}");
        assert_eq!(app.orders()[0].credits, 0, "{fault:?}");
    }
}

#[test]
fn a_query_works_after_the_token_is_forgotten() {
    let (mut app, mut sandbox) = (demo(Signing::Rsa), sandbox(Signing::Rsa));
    let reference = create(&mut app, &mut sandbox, NOW);
    let seconds = Command::AdvanceClock { seconds: 901 };
    sandbox.command(seconds, NOW).unwrap();
    let query = DemoAction::QueryQris {
        reference_no: reference,
    };
    let response = app.perform(&mut sandbox, &query, NOW);
    assert_eq!(body_of(&response)["responseCode"], "2005100");
    assert_eq!(app.orders().len(), 1);
}

#[test]
fn a_refused_order_is_not_kept() {
    let (mut app, mut sandbox) = (demo(Signing::Rsa), sandbox(Signing::Rsa));
    let action = DemoAction::CreateQris { amount: "1".into() };
    assert_eq!(app.perform(&mut sandbox, &action, NOW).status, 400);
    assert!(app.orders().is_empty());
}

/// A call from the provider, signed as the sandbox signs.
fn call(path: &str, body: Value) -> Delivery {
    let body = body.to_string().into_bytes();
    let request = latih_core::Request {
        method: "POST",
        path,
        body: &body,
    };
    let string = latih_core::Signed::Asymmetric { request }
        .string_to_sign(TIMESTAMP)
        .unwrap();
    let mut headers = Headers::default();
    headers.push("X-TIMESTAMP", TIMESTAMP);
    let signature = latih_core::sign_rsa(PROVIDER_PRIVATE, &string).unwrap();
    headers.push("X-SIGNATURE", signature);
    Delivery {
        id: DeliveryId(1),
        method: "POST".into(),
        url: format!("http://127.0.0.1:3000{path}"),
        headers,
        body,
        timeout_ms: 5000,
    }
}

#[test]
fn a_bill_is_answered_then_paid_once() {
    let mut app = demo(Signing::Rsa);
    let mut send = |path, body| match app.answer(&call(path, body), NOW) {
        DeliveryResult::Answer { body, .. } => serde_json::from_slice::<Value>(&body).unwrap(),
        other => panic!("{other:?}"),
    };
    let inquiry = json!({
        "partnerServiceId": "   12345", "customerNo": "1",
        "virtualAccountNo": "   123451", "inquiryRequestId": "inq-1",
    });
    let bill = send("/v1.0/transfer-va/inquiry", inquiry);
    assert_eq!(bill["responseCode"], "2002400");
    let payment = json!({
        "paymentRequestId": "inq-1",
        "paidAmount": bill["virtualAccountData"]["totalAmount"],
    });
    for _ in 0..2 {
        let paid = send("/v1.0/transfer-va/payment", payment.clone());
        assert_eq!(paid["responseCode"], "2002500");
    }
    assert_eq!(app.orders().len(), 1);
    assert_eq!(app.orders()[0].credits, 1);
}

/// Another merchant can copy the app's reference and amount, pay their own
/// order, and pass on the provider's signed callback.
#[test]
fn a_callback_for_another_merchants_order_is_not_credited() {
    let (mut app, mut sandbox) = (demo(Signing::Rsa), sandbox(Signing::Rsa));
    create(&mut app, &mut sandbox, NOW);
    let own = app.orders()[0].partner_reference_no.clone();
    let body = json!({
        "originalReferenceNo": "another-merchants-reference",
        "originalPartnerReferenceNo": own,
        "latestTransactionStatus": "00",
        "amount": { "value": "10000.00", "currency": "IDR" },
    });
    let answer = app.answer(&call(NOTIFY, body), NOW);
    let DeliveryResult::Answer { status, .. } = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(status, 404);
    assert_eq!(app.orders()[0].credits, 0);
}

#[test]
fn a_callback_has_curl_text_without_the_token() {
    let (mut app, mut hmac) = (demo(Signing::Hmac), sandbox(Signing::Hmac));
    let reference = create(&mut app, &mut hmac, NOW);
    pay(&mut hmac, &reference, None, NOW);
    let token = hmac.take_due(NOW).remove(0);
    let result = app.answer(&token, NOW);
    let DeliveryResult::Answer { body, .. } = &result else {
        panic!("{result:?}");
    };
    let answer: Value = serde_json::from_slice(body).unwrap();
    let secret_token = answer["accessToken"].as_str().unwrap().to_string();
    hmac.delivered(token.id, result, NOW);
    let delivery = hmac.take_due(NOW).remove(0);
    let view = hmac.view(NOW);
    let curl = view.callbacks.last().unwrap().curl.clone().unwrap();
    let hidden = delivery.curl().replace(&secret_token, "[hidden]");
    assert_eq!(curl, hidden);
    assert!(!serde_json::to_string(&view)
        .unwrap()
        .contains(&secret_token));
}

#[test]
fn a_callback_with_no_address_has_curl_text_that_verifies() {
    let mut config = config();
    config.callback_base_url = None;
    let mut sandbox = Sandbox::new(config).unwrap();
    let mut app = demo(Signing::Rsa);
    let reference = create(&mut app, &mut sandbox, NOW);
    pay(&mut sandbox, &reference, None, NOW);
    let entry = sandbox.view(NOW).callbacks.remove(0);
    assert_eq!(entry.outcome, CallbackOutcome::NotSent);
    let curl = entry.curl.unwrap();
    assert!(
        curl.contains(&format!("'http://localhost:3000{NOTIFY}'")),
        "{curl}"
    );
    let part = |start: &str| {
        let after = curl.split_once(start).unwrap().1;
        after.split_once('\'').unwrap().0.to_string()
    };
    let verified = latih_core::Verifier::rsa(PROVIDER_PUBLIC, None)
        .unwrap()
        .verify(&latih_core::Callback {
            method: "POST",
            path: NOTIFY,
            timestamp: Some(&part("X-TIMESTAMP: ")),
            signature: Some(&part("X-SIGNATURE: ")),
            authorization: None,
            body: part("--data-raw '").as_bytes(),
        });
    assert!(verified.is_ok(), "{curl}");

    pay_dropped(&mut app, &mut sandbox);
    assert_eq!(sandbox.view(NOW).callbacks.last().unwrap().curl, None);
}

fn pay_dropped(app: &mut DemoApp, sandbox: &mut Sandbox) {
    let reference = create(app, sandbox, NOW);
    pay(sandbox, &reference, Some(Fault::Dropped), NOW);
}

#[test]
fn a_buggy_app_credits_forgeries_and_repeats() {
    for (fault, credits) in [(Fault::BadSignature, 1), (Fault::DuplicateSameId, 2)] {
        let (mut app, mut sandbox) = (demo(Signing::Rsa), sandbox(Signing::Rsa));
        app.set_buggy(true);
        let reference = create(&mut app, &mut sandbox, NOW);
        pay(&mut sandbox, &reference, Some(fault), NOW);
        deliver(&mut app, &mut sandbox, NOW);
        assert_eq!(app.orders()[0].credits, credits, "{fault:?}");
    }
}

#[test]
fn a_sample_payment_needs_no_app() {
    let mut sandbox = sandbox(Signing::Rsa);
    let sample = Command::Sample {
        product: Product::Qris,
    };
    let outcome = sandbox.command(sample, NOW).unwrap();
    let view = sandbox.view(NOW);
    assert_eq!(
        Some(view.payments[0].reference_no.clone()),
        outcome.reference_no
    );
    assert!(view.requests.is_empty());
}
