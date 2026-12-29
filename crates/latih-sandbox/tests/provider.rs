//! The callback of each provider and product: its exact path, signing, headers
//! and body. The expected values are written out here, from the documents, not
//! read from the table.

mod common;

use common::*;
use latih_core::{TokenRequest, TokenVerifier, Verifier};
use latih_sandbox::*;
use serde_json::{json, Value};

const PLAIN: &[&str] = &[
    "Content-Type",
    "X-TIMESTAMP",
    "X-SIGNATURE",
    "X-PARTNER-ID",
    "X-EXTERNAL-ID",
    "CHANNEL-ID",
];
const NO_CHANNEL: &[&str] = &[
    "Content-Type",
    "X-TIMESTAMP",
    "X-SIGNATURE",
    "X-PARTNER-ID",
    "X-EXTERNAL-ID",
];
const WITH_TOKEN: &[&str] = &[
    "Content-Type",
    "X-TIMESTAMP",
    "X-SIGNATURE",
    "X-PARTNER-ID",
    "X-EXTERNAL-ID",
    "CHANNEL-ID",
    "Authorization",
];
const CLIENT_KEY: &[&str] = &["Content-Type", "X-TIMESTAMP", "X-CLIENT-KEY", "X-SIGNATURE"];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Rsa,
    Hmac,
    /// RSA over `clientId|X-TIMESTAMP`.
    ClientKey,
}

struct Paid {
    app: App,
    delivery: Delivery,
    reference: String,
}

/// Makes a payment as an app would, pays it, and returns the callback.
fn paid(provider: Option<&str>, product: Product, kind: Kind) -> Paid {
    let mut config = config();
    config.provider = provider.map(String::from);
    if kind == Kind::Hmac {
        config.callback_signing = Signing::Hmac;
    }
    let mut app = App::with(config);
    let (path, body, kind_name, action) = match product {
        Product::Qris => (
            "/v1.0/qr/qr-mpm-generate",
            json!({ "partnerReferenceNo": "p1", "amount": money("10000.00"), "storeId": "S1" }),
            "qris",
            "pay",
        ),
        Product::Va => (
            "/v1.0/transfer-va/create-va",
            json!({
                "partnerServiceId": "   12345", "customerNo": "1",
                "virtualAccountName": "Budi", "trxId": "p1",
                "totalAmount": money("10000.00"), "virtualAccountTrxType": "C",
            }),
            "va",
            "pay",
        ),
        _ => (
            "/v1.0/debit/payment-host-to-host",
            json!({ "partnerReferenceNo": "p1", "amount": money("10000.00"), "externalStoreId": "S1" }),
            "debit",
            "approve",
        ),
    };
    let (code, reply) = app.post(path, body);
    assert!(code.starts_with("200"), "{reply}");
    let reference = app.view().payments[0].reference_no.clone();
    app.json_command(json!({ "type": kind_name, "action": action, "reference_no": reference }))
        .unwrap();
    let mut due = app.due();
    if kind == Kind::Hmac {
        assert_eq!(
            due[0].url,
            "http://127.0.0.1:3000/api/v1.0/access-token/b2b"
        );
        let answer = json!({ "accessToken": "app-token-xyz", "expiresIn": "900" });
        app.answer(due[0].id, 200, answer);
        due = app.due();
    }
    assert_eq!(due.len(), 1);
    Paid {
        app,
        delivery: due.remove(0),
        reference,
    }
}

fn check_signature(delivery: &Delivery, kind: Kind) {
    match kind {
        Kind::Rsa => {
            let verifier = Verifier::rsa(PROVIDER_PUBLIC, None).unwrap();
            verify(&verifier, delivery).unwrap();
        }
        Kind::Hmac => {
            let verifier = Verifier::hmac(SECRET, None).unwrap();
            verify(&verifier, delivery).unwrap();
        }
        Kind::ClientKey => {
            let request = TokenRequest {
                client_id: delivery.headers.get("X-CLIENT-KEY").unwrap(),
                timestamp: delivery.headers.get("X-TIMESTAMP"),
                signature: delivery.headers.get("X-SIGNATURE"),
            };
            TokenVerifier::new(CLIENT_ID, PROVIDER_PUBLIC, None)
                .unwrap()
                .verify_token_request(&request, (NOW / 1000) as i64)
                .unwrap();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn case(
    provider: Option<&str>,
    product: Product,
    path: &str,
    kind: Kind,
    headers: &[&str],
    channel: Option<&str>,
    first_wait_minutes: u64,
    body: impl FnOnce(&str, &Value) -> Value,
) {
    let mut paid = paid(provider, product, kind);
    let delivery = &paid.delivery;
    let who = format!("{provider:?} {product:?}");
    assert_eq!(
        delivery.url,
        format!("http://127.0.0.1:3000/api{path}"),
        "{who}"
    );
    let names: Vec<_> = delivery.headers.0.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, headers, "{who}");
    assert_eq!(delivery.headers.get("CHANNEL-ID"), channel, "{who}");
    check_signature(delivery, kind);
    let sent = json_of(delivery);
    let expected = body(&paid.reference, &sent);
    assert_eq!(sent, expected, "{who}");
    // The bytes too: nothing is sent that the value above does not show.
    assert_eq!(delivery.body, expected.to_string().into_bytes(), "{who}");

    paid.app.answer(delivery.id, 500, json!({}));
    assert_eq!(
        paid.app.sandbox.next_due(),
        Some(NOW + first_wait_minutes * 60_000),
        "{who}"
    );
}

fn qr(reference: &str) -> Value {
    json!({
        "originalReferenceNo": reference,
        "originalPartnerReferenceNo": "p1",
        "latestTransactionStatus": "00",
        "transactionStatusDesc": "success",
        "amount": money("10000.00"),
        "additionalInfo": {},
        "externalStoreId": "S1",
    })
}

fn debit(reference: &str, sent: &Value) -> Value {
    let mut body = qr(reference);
    // The ID of the create request, which the helper counts.
    body["originalExternalId"] = "1".into();
    body["createdTime"] = TIMESTAMP.into();
    body["finishedTime"] = TIMESTAMP.into();
    assert_eq!(sent["originalReferenceNo"], reference);
    body
}

/// What every virtual account body shares.
fn va(sent: &Value) -> Value {
    json!({
        "partnerServiceId": "   12345",
        "customerNo": "1",
        "virtualAccountNo": "   123451",
        "trxId": "p1",
        "paymentRequestId": sent["paymentRequestId"],
        "paidAmount": money("10000.00"),
    })
}

fn with(mut body: Value, more: Value) -> Value {
    for (name, value) in more.as_object().unwrap() {
        body[name] = value.clone();
    }
    body
}

fn default_va(sent: &Value) -> Value {
    with(
        va(sent),
        json!({
            "virtualAccountName": "Budi",
            "totalAmount": money("10000.00"),
            "cumulativePaymentAmount": money("10000.00"),
            "trxDateTime": TIMESTAMP,
        }),
    )
}

/// A virtual account is still open when its payment is reported.
const A_DAY_LATER: &str = "2026-01-16T10:00:00+07:00";
const QR: &str = "/v1.0/qr/qr-mpm-notify";
const VA: &str = "/v1.0/transfer-va/payment";
const DEBIT: &str = "/v1.0/debit/notify";
const OURS: Option<&str> = Some("95221");
const T: &str = "LATIH-TEST";

#[test]
fn without_a_provider_nothing_changes() {
    case(
        None,
        Product::Qris,
        QR,
        Kind::Rsa,
        PLAIN,
        OURS,
        2,
        |r, _| qr(r),
    );
    case(None, Product::Va, VA, Kind::Rsa, PLAIN, OURS, 2, |_, s| {
        default_va(s)
    });
    case(
        None,
        Product::Debit,
        DEBIT,
        Kind::Rsa,
        PLAIN,
        OURS,
        2,
        debit,
    );
}

#[test]
fn bca() {
    let path = "/openapi/v1.0/transfer-va/payment";
    let channel = Some("95231");
    case(
        Some("bca"),
        Product::Va,
        path,
        Kind::Rsa,
        PLAIN,
        channel,
        2,
        |_, s| {
            with(
                default_va(s),
                json!({ "channelCode": 6011, "flagAdvise": "N", "referenceNo": T }),
            )
        },
    );
}

#[test]
fn midtrans() {
    let name = Some("midtrans");
    case(
        name,
        Product::Qris,
        QR,
        Kind::Rsa,
        NO_CHANNEL,
        None,
        2,
        |r, _| {
            let mut body = qr(r);
            body.as_object_mut().unwrap().remove("externalStoreId");
            body["externalStoreID"] = "S1".into();
            body["additionalInfo"] = json!({ "qris": {
                "issuerName": T, "acquirerName": T, "transactionType": "OFF-US",
            } });
            body
        },
    );
    case(
        name,
        Product::Va,
        VA,
        Kind::Rsa,
        NO_CHANNEL,
        None,
        2,
        |_, s| {
            with(
                va(s),
                json!({ "additionalInfo": {
                    "paymentFlagStatus": "00", "bank": T, "merchantId": T, "paidTime": TIMESTAMP,
                } }),
            )
        },
    );
    case(
        name,
        Product::Debit,
        DEBIT,
        Kind::Rsa,
        PLAIN,
        OURS,
        2,
        |r, s| {
            let detail = json!({ "payMethod": T, "payOption": T });
            with(
                debit(r, s),
                json!({ "additionalInfo": { "userPaymentDetails": [detail] } }),
            )
        },
    );
}

#[test]
fn doku() {
    let name = Some("doku");
    case(
        name,
        Product::Va,
        VA,
        Kind::Hmac,
        WITH_TOKEN,
        OURS,
        30,
        |_, s| {
            with(
                va(s),
                json!({
                    "virtualAccountName": "Budi",
                    "trxDateTime": TIMESTAMP,
                    "additionalInfo": { "channel": "VIRTUAL_ACCOUNT_BRI" },
                }),
            )
        },
    );
    case(
        name,
        Product::Debit,
        DEBIT,
        Kind::Hmac,
        WITH_TOKEN,
        OURS,
        30,
        |r, _| {
            json!({
                "originalReferenceNo": r,
                "originalPartnerReferenceNo": "p1",
                "originalExternalId": "1",
                "latestTransactionStatus": "00",
                "transactionStatusDesc": "success",
                "amount": money("10000.00"),
                "additionalInfo": {
                    "channelId": T, "channel": T, "accountType": T,
                    "custIdMerchant": T, "paymentType": T,
                },
            })
        },
    );
}

#[test]
fn durianpay() {
    let name = Some("durianpay");
    let path = "/callback/v1.0/qr/qr-mpm-notify";
    case(
        name,
        Product::Qris,
        path,
        Kind::Rsa,
        PLAIN,
        OURS,
        2,
        |r, _| {
            json!({
                "originalReferenceNo": r,
                "latestTransactionStatus": "00",
                "transactionStatusDesc": "success",
                "amount": money("10000.00"),
                "additionalInfo": {
                    "terminalID": T, "externalStoreId": "S1", "rrn": T, "issuerName": T,
                    "isLive": false, "createdTime": TIMESTAMP, "paidTime": TIMESTAMP,
                    "updatedTime": TIMESTAMP, "failureReason": {}, "customerInfo": {},
                },
            })
        },
    );
    let path = "/callback/v1.0/transfer-va/payment";
    case(
        name,
        Product::Va,
        path,
        Kind::Rsa,
        PLAIN,
        OURS,
        2,
        |_, s| {
            with(
                va(s),
                json!({
                    "trxDateTime": TIMESTAMP,
                    "additionalInfo": {
                        "latestTransactionStatus": "00", "transactionStatusDesc": "success",
                        "bankCode": T, "payerBank": T, "payerName": T,
                        "expiredDate": A_DAY_LATER, "customerInfo": {}, "failureReason": {},
                    },
                }),
            )
        },
    );
}

#[test]
fn winpay() {
    let name = Some("winpay");
    case(
        name,
        Product::Qris,
        QR,
        Kind::Rsa,
        PLAIN,
        OURS,
        2,
        |r, _| {
            json!({
                "originalReferenceNo": r,
                "originalPartnerReferenceNo": "p1",
                "latestTransactionStatus": "00",
                "amount": money("10000.00"),
                "additionalInfo": {
                    "channel": T, "contractId": T, "brandName": T, "rrn": T, "buyerRef": T,
                    "nmid": T, "terminalId": T, "feeAmount": "0.00", "nettAmount": "10000.00",
                },
            })
        },
    );
    case(
        name,
        Product::Va,
        VA,
        Kind::Rsa,
        NO_CHANNEL,
        None,
        2,
        |_, s| {
            with(
                va(s),
                json!({
                    "virtualAccountName": "Budi",
                    "trxDateTime": TIMESTAMP,
                    "additionalInfo": { "contractId": T, "channel": T },
                }),
            )
        },
    );
}

#[test]
fn faspay() {
    let name = Some("faspay");
    let date = "2026-01-15 10:00:00";
    case(
        name,
        Product::Qris,
        QR,
        Kind::Rsa,
        PLAIN,
        OURS,
        2,
        |r, _| {
            let mut body = qr(r);
            body.as_object_mut().unwrap().remove("externalStoreId");
            body["additionalInfo"] =
                json!({ "paymentDate": date, "channelCode": T, "merchantId": T });
            body
        },
    );
    case(name, Product::Va, VA, Kind::Rsa, PLAIN, OURS, 2, |_, s| {
        with(
            va(s),
            json!({
                "paymentRequestId": "   123451",
                "additionalInfo": {
                    "paymentDate": date, "channelCode": T, "merchantId": T,
                    "latestTransactionStatus": "00", "transactionStatusDesc": "success",
                },
            }),
        )
    });
}

#[test]
fn nicepay() {
    let name = Some("nicepay");
    let path = "/api/v1.0/qr/qr-mpm-notify";
    case(
        name,
        Product::Qris,
        path,
        Kind::ClientKey,
        CLIENT_KEY,
        None,
        2,
        |r, _| {
            with(
                qr(r),
                json!({ "additionalInfo": {
                    "transactionDateTime": TIMESTAMP, "paymentTrxSn": T, "userId": T,
                } }),
            )
        },
    );
    let path = "/api/v1.0/transfer-va/payment";
    case(
        name,
        Product::Va,
        path,
        Kind::ClientKey,
        CLIENT_KEY,
        None,
        2,
        |_, s| {
            with(
                va(s),
                json!({
                    "virtualAccountName": "Budi",
                    "trxDateTime": TIMESTAMP,
                    "additionalInfo": {
                        "bankCd": T, "goodsNm": T,
                        "vacctValidDt": "20260116", "vacctValidTm": "100000",
                    },
                }),
            )
        },
    );
}

#[test]
fn the_table_holds_these_pairs_only() {
    use Product::{Debit, Qris, Va};
    let held: Vec<_> = provider::PROFILES
        .iter()
        .map(|p| (p.name, p.product))
        .collect();
    assert_eq!(
        held,
        [
            ("bca", Va),
            ("midtrans", Qris),
            ("midtrans", Va),
            ("midtrans", Debit),
            ("doku", Va),
            ("doku", Debit),
            ("durianpay", Qris),
            ("durianpay", Va),
            ("winpay", Qris),
            ("winpay", Va),
            ("faspay", Qris),
            ("faspay", Va),
            ("nicepay", Qris),
            ("nicepay", Va),
        ]
    );
    for profile in provider::PROFILES {
        assert!(!profile.sources.is_empty(), "{}", profile.name);
    }
}

#[test]
fn a_qr_is_open_as_long_as_the_provider_says() {
    for (name, minutes) in [
        (None, 15),
        (Some("midtrans"), 15),
        (Some("durianpay"), 24 * 60),
        (Some("nicepay"), 5),
    ] {
        let mut config = config();
        config.provider = name.map(String::from);
        let mut app = App::with(config);
        let product = Product::Qris;
        app.command(Command::Sample { product }).unwrap();
        let expires = app.view().payments[0].expires_at.clone().unwrap();
        assert_eq!(expires, timestamp(NOW + minutes * 60_000), "{name:?}");
    }
}

#[test]
fn an_address_in_the_settings_beats_the_profile() {
    for key in ["/callback/v1.0/qr/qr-mpm-notify", QR] {
        let mut config = config();
        config.provider = Some("durianpay".into());
        config
            .callback_overrides
            .insert(key.into(), "http://127.0.0.1:3000/own".into());
        let mut app = App::with(config);
        let product = Product::Qris;
        app.command(Command::Sample { product }).unwrap();
        let reference = app.view().payments[0].reference_no.clone();
        app.json_command(json!({ "type": "qris", "action": "pay", "reference_no": reference }))
            .unwrap();
        assert_eq!(app.due()[0].url, "http://127.0.0.1:3000/own", "{key}");
    }
}

#[test]
fn an_unknown_provider_is_refused() {
    let mut config = config();
    config.provider = Some("nobody".into());
    assert_eq!(Sandbox::new(config).unwrap_err(), ConfigError::Provider);
}

/// What each profile changes besides the body and the path.
#[test]
fn each_profile_has_its_times_and_signing() {
    let midtrans: Option<&[u64]> = Some(&[120, 600, 1800, 5400, 12_600]);
    let doku: Option<&[u64]> = Some(&[1800, 19_800, 21_600]);
    let durianpay: Option<&[u64]> = Some(&[120, 180, 300, 4800, 7200]);
    let winpay: Option<&[u64]> = Some(&[120, 600]);
    let day = Some(86_400_000);
    let minutes = |n: u64| Some(n * 60_000);
    let found: Vec<_> = provider::PROFILES
        .iter()
        .map(|p| (p.name, p.signing, p.retry_seconds, p.open_ms, p.signs_body))
        .collect();
    let (rsa, hmac) = (Some(Signing::Rsa), Some(Signing::Hmac));
    assert_eq!(
        found,
        [
            ("bca", None, None, None, true),
            ("midtrans", rsa, midtrans, minutes(15), true),
            ("midtrans", rsa, midtrans, day, true),
            ("midtrans", rsa, midtrans, None, true),
            ("doku", hmac, doku, None, true),
            ("doku", hmac, doku, None, true),
            ("durianpay", rsa, durianpay, day, true),
            ("durianpay", rsa, durianpay, None, true),
            ("winpay", rsa, winpay, None, true),
            ("winpay", rsa, winpay, None, true),
            ("faspay", rsa, None, None, true),
            ("faspay", rsa, None, None, true),
            ("nicepay", rsa, None, minutes(5), false),
            ("nicepay", rsa, None, None, false),
        ]
    );
    for profile in provider::PROFILES {
        assert!(!profile.label.is_empty(), "{}", profile.name);
    }
    for name in provider::names() {
        let signs = provider::signing(name);
        let expected = match name {
            "bca" => None,
            "doku" => hmac,
            _ => rsa,
        };
        assert_eq!(signs, expected, "{name}");
        assert!(provider::of(name).all(|p| p.name == name));
        assert!(provider::of(name).count() > 0);
    }
}

#[test]
fn a_fault_a_signature_would_not_show_is_refused() {
    for (name, signing, refused) in [
        ("nicepay", Signing::Rsa, true),
        ("nicepay", Signing::Hmac, false),
        ("bca", Signing::Rsa, false),
    ] {
        for fault in [Fault::TamperedBody, Fault::WrongPath] {
            let mut config = config();
            config.provider = Some(name.into());
            config.callback_signing = signing;
            let mut app = App::with(config);
            app.command(Command::Sample {
                product: Product::Va,
            })
            .unwrap();
            let reference = app.view().payments[0].reference_no.clone();
            let done = app.json_command(json!({
                "type": "va", "action": "pay", "reference_no": reference, "fault": fault,
            }));
            assert_eq!(done.is_err(), refused, "{name} {signing:?} {fault:?}");
        }
    }
}
