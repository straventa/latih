//! Callbacks shaped the way a named provider's public documents describe: one
//! table, and one small function for each body shape. Unofficial: no provider
//! made or checked it. The documents were read on 2026-12-28.
//!
//! Where a fact is missing or uncertain, the entry keeps Latih's own default
//! and says so in its notes. An added text field whose value no document gives
//! holds `LATIH-TEST`; added amounts, times, flags and status texts are Latih's
//! test values.

use crate::{time, Millis, Product, Signing};
use serde_json::{json, Map, Value};

/// The callback of one product, as one provider's documents describe it.
pub struct Profile {
    /// The name used in `latih.toml` and `--provider`.
    pub name: &'static str,
    /// The name as the provider writes it.
    pub label: &'static str,
    pub product: Product,
    /// The path under the app's address.
    pub path: &'static str,
    /// `None`: not known, so Latih's default is used.
    pub signing: Option<Signing>,
    /// False: the RSA signature covers `clientId|X-TIMESTAMP` only, and
    /// `X-CLIENT-KEY` is sent.
    pub signs_body: bool,
    /// Headers of the default callback that are not sent.
    pub without: &'static [&'static str],
    /// The `CHANNEL-ID`, if it is not Latih's own.
    pub channel_id: Option<&'static str>,
    /// Changes the default body. The second value is the time of the callback.
    shape: fn(&mut Value, Millis),
    /// Seconds to wait after each failed attempt. `None`: Latih's default.
    pub retry_seconds: Option<&'static [u64]>,
    /// How long a QR or a virtual account is open when the app gives no time.
    /// `None`: Latih's default.
    pub open_ms: Option<u64>,
    pub sources: &'static [&'static str],
    pub notes: &'static [&'static str],
}

impl Profile {
    pub fn shape(&self, body: &mut Value, now: Millis) {
        (self.shape)(body, now);
    }

    /// Takes out and changes the headers of a default callback.
    pub fn headers(&self, headers: &mut Vec<(String, String)>, client_id: &str) {
        headers.retain(|(name, _)| !self.without.contains(&name.as_str()));
        if let Some(channel) = self.channel_id {
            for (name, value) in headers.iter_mut() {
                if name == "CHANNEL-ID" {
                    *value = channel.into();
                }
            }
        }
        if !self.signs_body {
            let at = headers.len().min(2);
            headers.insert(at, ("X-CLIENT-KEY".into(), client_id.into()));
        }
    }

    /// The RSA string to sign, if it is not the SNAP one.
    pub fn string_to_sign(&self, client_id: &str, time: &str) -> Option<String> {
        (!self.signs_body).then(|| format!("{client_id}|{time}"))
    }
}

/// The profile of one provider and product.
pub fn find(name: &str, product: Product) -> Option<&'static Profile> {
    PROFILES
        .iter()
        .find(|p| p.name == name && p.product == product)
}

/// The profiles of one provider.
pub fn of(name: &str) -> impl Iterator<Item = &'static Profile> + '_ {
    PROFILES.iter().filter(move |p| p.name == name)
}

/// How a provider signs, where its documents say.
pub fn signing(name: &str) -> Option<Signing> {
    of(name).find_map(|p| p.signing)
}

/// The known names, in the order of the table.
pub fn names() -> Vec<&'static str> {
    let mut names: Vec<_> = PROFILES.iter().map(|p| p.name).collect();
    names.dedup();
    names
}

const TEST: &str = "LATIH-TEST";

/// Removes every field that is not named.
fn keep(body: &mut Value, names: &[&str]) {
    if let Some(fields) = body.as_object_mut() {
        fields.retain(|name, _| names.contains(&name.as_str()));
    }
}

/// Adds fields to `additionalInfo`.
fn info(body: &mut Value, more: Value) {
    let mut fields = match body["additionalInfo"].take() {
        Value::Object(fields) => fields,
        _ => Map::new(),
    };
    if let Value::Object(more) = more {
        fields.extend(more);
    }
    body["additionalInfo"] = fields.into();
}

fn name_the_account(body: &mut Value) {
    if body.get("virtualAccountName").is_none() {
        body["virtualAccountName"] = TEST.into();
    }
}

/// `YYYY-MM-DD HH:MM:SS`.
fn plain_time(time: &str) -> String {
    time.chars().take(19).collect::<String>().replace('T', " ")
}

fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

fn bca_va(body: &mut Value, _now: Millis) {
    body["channelCode"] = 6011.into();
    body["flagAdvise"] = "N".into();
    body["referenceNo"] = TEST.into();
}

fn midtrans_qris(body: &mut Value, _now: Millis) {
    if let Some(store) = body
        .as_object_mut()
        .and_then(|b| b.remove("externalStoreId"))
    {
        body["externalStoreID"] = store;
    }
    let qris = json!({ "issuerName": TEST, "acquirerName": TEST, "transactionType": "OFF-US" });
    info(body, json!({ "qris": qris }));
}

fn midtrans_debit(body: &mut Value, _now: Millis) {
    let detail = json!({ "payMethod": TEST, "payOption": TEST });
    info(body, json!({ "userPaymentDetails": [detail] }));
}

fn midtrans_va(body: &mut Value, now: Millis) {
    keep(
        body,
        &[
            "partnerServiceId",
            "customerNo",
            "virtualAccountNo",
            "trxId",
            "paymentRequestId",
            "paidAmount",
        ],
    );
    let more = json!({ "paymentFlagStatus": "00", "bank": TEST, "merchantId": TEST, "paidTime": time::format(now) });
    info(body, more);
}

fn doku_va(body: &mut Value, _now: Millis) {
    keep(
        body,
        &[
            "partnerServiceId",
            "customerNo",
            "virtualAccountNo",
            "virtualAccountName",
            "trxId",
            "paymentRequestId",
            "paidAmount",
            "trxDateTime",
        ],
    );
    name_the_account(body);
    info(body, json!({ "channel": "VIRTUAL_ACCOUNT_BRI" }));
}

fn doku_debit(body: &mut Value, _now: Millis) {
    keep(
        body,
        &[
            "originalPartnerReferenceNo",
            "originalReferenceNo",
            "originalExternalId",
            "latestTransactionStatus",
            "transactionStatusDesc",
            "amount",
            "additionalInfo",
        ],
    );
    let more = json!({
        "channelId": TEST,
        "channel": TEST,
        "accountType": TEST,
        "custIdMerchant": TEST,
        "paymentType": TEST,
    });
    info(body, more);
}

fn durianpay_qris(body: &mut Value, now: Millis) {
    let time = time::format(now);
    let store = body["externalStoreId"].as_str().unwrap_or(TEST).to_string();
    keep(
        body,
        &[
            "originalReferenceNo",
            "latestTransactionStatus",
            "transactionStatusDesc",
            "amount",
        ],
    );
    let more = json!({
        "terminalID": TEST,
        "externalStoreId": store,
        "rrn": TEST,
        "issuerName": TEST,
        "isLive": false,
        "createdTime": time,
        "paidTime": time,
        "updatedTime": time,
        "failureReason": {},
        "customerInfo": {},
    });
    info(body, more);
}

fn durianpay_va(body: &mut Value, now: Millis) {
    let expires = time::format(now.saturating_add(DAY));
    keep(
        body,
        &[
            "partnerServiceId",
            "customerNo",
            "virtualAccountNo",
            "trxId",
            "paymentRequestId",
            "paidAmount",
            "trxDateTime",
        ],
    );
    let more = json!({
        "latestTransactionStatus": "00",
        "transactionStatusDesc": "success",
        "bankCode": TEST,
        "payerBank": TEST,
        "payerName": TEST,
        "expiredDate": expires,
        "customerInfo": {},
        "failureReason": {},
    });
    info(body, more);
}

fn faspay_qris(body: &mut Value, now: Millis) {
    keep(
        body,
        &[
            "originalPartnerReferenceNo",
            "originalReferenceNo",
            "latestTransactionStatus",
            "transactionStatusDesc",
            "amount",
        ],
    );
    let more = json!({ "paymentDate": plain_time(&time::format(now)), "channelCode": TEST, "merchantId": TEST });
    info(body, more);
}

fn faspay_va(body: &mut Value, now: Millis) {
    keep(
        body,
        &[
            "partnerServiceId",
            "customerNo",
            "virtualAccountNo",
            "trxId",
            "paidAmount",
        ],
    );
    body["paymentRequestId"] = body["virtualAccountNo"].clone();
    let more = json!({
        "paymentDate": plain_time(&time::format(now)),
        "channelCode": TEST,
        "merchantId": TEST,
        "latestTransactionStatus": "00",
        "transactionStatusDesc": "success",
    });
    info(body, more);
}

fn nicepay_qris(body: &mut Value, now: Millis) {
    if body.get("externalStoreId").is_none() {
        body["externalStoreId"] = TEST.into();
    }
    let more =
        json!({ "transactionDateTime": time::format(now), "paymentTrxSn": TEST, "userId": TEST });
    info(body, more);
}

fn nicepay_va(body: &mut Value, now: Millis) {
    keep(
        body,
        &[
            "partnerServiceId",
            "customerNo",
            "virtualAccountNo",
            "virtualAccountName",
            "trxId",
            "paymentRequestId",
            "paidAmount",
            "trxDateTime",
        ],
    );
    name_the_account(body);
    // Later than the payment: the account was still open when it was paid.
    let digits = digits(&plain_time(&time::format(now.saturating_add(DAY))));
    let (date, clock) = digits.split_at(digits.len().min(8));
    let more =
        json!({ "bankCd": TEST, "goodsNm": TEST, "vacctValidDt": date, "vacctValidTm": clock });
    info(body, more);
}

fn winpay_va(body: &mut Value, _now: Millis) {
    keep(
        body,
        &[
            "partnerServiceId",
            "customerNo",
            "virtualAccountNo",
            "virtualAccountName",
            "trxId",
            "paymentRequestId",
            "paidAmount",
            "trxDateTime",
        ],
    );
    name_the_account(body);
    info(body, json!({ "contractId": TEST, "channel": TEST }));
}

fn winpay_qris(body: &mut Value, _now: Millis) {
    keep(
        body,
        &[
            "originalReferenceNo",
            "originalPartnerReferenceNo",
            "latestTransactionStatus",
            "amount",
        ],
    );
    let nett = body["amount"]["value"].clone();
    let more = json!({
        "channel": TEST,
        "contractId": TEST,
        "brandName": TEST,
        "rrn": TEST,
        "buyerRef": TEST,
        "nmid": TEST,
        "terminalId": TEST,
        "feeAmount": "0.00",
        "nettAmount": nett,
    });
    info(body, more);
}

const QR: &str = "/v1.0/qr/qr-mpm-notify";
const VA: &str = "/v1.0/transfer-va/payment";
const DEBIT: &str = "/v1.0/debit/notify";

const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;

const MIDTRANS_WAITS: &str = "Midtrans does not say what its retry delays count from: Latih reads them as gaps between attempts. With its circuit breaker on, it skips the first attempt.";
const MIDTRANS_OPTIONAL: &str =
    "amount and originalPartnerReferenceNo are optional at Midtrans: Latih always sends them.";
const DURIANPAY_HEADERS: &str = "Durianpay appears to document only X-SIGNATURE and X-TIMESTAMP on callbacks (not confirmed). The other headers are Latih's default: do not rely on them.";
const DURIANPAY_PATH: &str = "The path is Durianpay's example. It posts to the URL set in its dashboard: name yours in callback_urls.";
const NICEPAY_KEY: &str = "NICEPAY verifies with a public key for notifications, sent by email, not the transaction API key. Here it is Latih's key.";
const NICEPAY_TABLE: &str = "NICEPAY's header table appears to contradict its RSA instructions (not confirmed): Latih follows the instructions.";

const BCA_DOCS: &str = "https://developer.bca.co.id/en/Dokumentasi";
const MIDTRANS_NOTICE: &str = "https://docs.midtrans.com/reference/payment-notification-api";
const DOKU_SIGNATURE: &str =
    "https://developers.doku.com/get-started-with-doku-api/signature-component/snap/symmetric-signature";
const DOKU_RETRY: &str =
    "https://developers.doku.com/get-started-with-doku-api/notification/retry-notification.md";
const DURIANPAY_QR: &str = "https://docs.durianpay.id/docs/snap-qris-notify-callback-handling";
const WINPAY_QR: &str = "https://docs.winpay.id/en/payments/snap-api/qris";
const WINPAY_VA: &str = "https://docs.winpay.id/en/payments/snap-api/virtual-account";
const WINPAY_SIGNATURE: &str =
    "https://docs.winpay.id/en/payments/snap-api/signature-callback-validation";
const FASPAY_SIGNATURE: &str =
    "https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/signature-snap";
const NICEPAY_QR: &str = "https://docs.nicepay.co.id/nicepay-api-snap-notification-qris";
const NICEPAY_VA: &str =
    "https://docs.nicepay.co.id/nicepay-api-snap-notification-virtual-account.md";

/// Every entry overrides these fields only.
const BASE: Profile = Profile {
    name: "",
    label: "",
    product: Product::Qris,
    path: QR,
    signing: Some(Signing::Rsa),
    signs_body: true,
    without: &[],
    channel_id: None,
    shape: |_, _| {},
    retry_seconds: None,
    open_ms: None,
    sources: &[],
    notes: &[],
};

const BCA: Profile = Profile {
    name: "bca",
    label: "BCA",
    ..BASE
};
const MIDTRANS: Profile = Profile {
    name: "midtrans",
    label: "Midtrans",
    retry_seconds: Some(&[120, 600, 1800, 5400, 12_600]),
    sources: &[MIDTRANS_NOTICE],
    ..BASE
};
const DOKU: Profile = Profile {
    name: "doku",
    label: "DOKU",
    signing: Some(Signing::Hmac),
    // 30 minutes, 6 hours and 12 hours after the first attempt.
    retry_seconds: Some(&[1800, 19_800, 21_600]),
    ..BASE
};
const DURIANPAY: Profile = Profile {
    name: "durianpay",
    label: "Durianpay",
    // 2, 5, 10, 90 and 210 minutes after the first attempt.
    retry_seconds: Some(&[120, 180, 300, 4800, 7200]),
    ..BASE
};
const WINPAY: Profile = Profile {
    name: "winpay",
    label: "Winpay",
    // 3 attempts. No interval is given, so these are Latih's first two.
    retry_seconds: Some(&[120, 600]),
    ..BASE
};
const FASPAY: Profile = Profile {
    name: "faspay",
    label: "Faspay",
    ..BASE
};
const NICEPAY: Profile = Profile {
    name: "nicepay",
    label: "NICEPAY",
    signs_body: false,
    without: &["X-PARTNER-ID", "X-EXTERNAL-ID", "CHANNEL-ID"],
    ..BASE
};

/// One entry for each provider and product whose documents describe a callback.
pub const PROFILES: &[Profile] = &[
    Profile {
        product: Product::Va,
        path: "/openapi/v1.0/transfer-va/payment",
        signing: None,
        channel_id: Some("95231"),
        shape: bca_va,
        sources: &[BCA_DOCS],
        notes: &[
            "How BCA signs callbacks is not clearly stated: Latih's default signing.",
            "BCA's sample has Authorization and ORIGIN: Latih sends Authorization with hmac only, and no ORIGIN.",
            "Retry times are not stated: Latih's default. flagAdvise stays N.",
            "The QRIS notification could not be read, so there is no qris profile.",
        ],
        ..BCA
    },
    Profile {
        without: &["CHANNEL-ID"],
        shape: midtrans_qris,
        open_ms: Some(15 * MINUTE),
        sources: &[MIDTRANS_NOTICE, "https://docs.midtrans.com/reference/mpm-api-qris.md"],
        notes: &[MIDTRANS_WAITS, MIDTRANS_OPTIONAL],
        ..MIDTRANS
    },
    Profile {
        product: Product::Va,
        path: VA,
        without: &["CHANNEL-ID"],
        shape: midtrans_va,
        open_ms: Some(DAY),
        sources: &[
            MIDTRANS_NOTICE,
            "https://docs.midtrans.com/reference/virtual-account-api-bank-transfer.md",
        ],
        notes: &[
            "One Midtrans page says virtual accounts still use its older, non-SNAP notification.",
            MIDTRANS_WAITS,
        ],
        ..MIDTRANS
    },
    Profile {
        product: Product::Debit,
        path: DEBIT,
        shape: midtrans_debit,
        notes: &[MIDTRANS_WAITS, MIDTRANS_OPTIONAL],
        ..MIDTRANS
    },
    Profile {
        product: Product::Va,
        path: VA,
        shape: doku_va,
        sources: &[
            DOKU_SIGNATURE,
            "https://developers.doku.com/accept-payments/direct-api/snap/integration-guide/virtual-account/bri-virtual-account.md",
            DOKU_RETRY,
        ],
        notes: &[
            "DOKU posts to the address you register: the path here is Latih's default.",
            "The body is that of DOKU's BRI virtual account page.",
            "The headers are Latih's default. DOKU's page appears to give CHANNEL-ID H2H and an access token in Authorization (not confirmed).",
        ],
        ..DOKU
    },
    Profile {
        product: Product::Debit,
        path: DEBIT,
        shape: doku_debit,
        sources: &[
            DOKU_SIGNATURE,
            "https://developers.doku.com/get-started-with-doku-api/notification/http-notification-sample-for-snap.md",
            DOKU_RETRY,
        ],
        notes: &[
            "DOKU posts to the address you register: the path here is Latih's default.",
            "The headers are Latih's default. DOKU's page appears to give an optional CHANNEL-ID, default DH, and no Authorization header, though its signature covers a token (not confirmed).",
        ],
        ..DOKU
    },
    Profile {
        path: "/callback/v1.0/qr/qr-mpm-notify",
        shape: durianpay_qris,
        open_ms: Some(DAY),
        sources: &[DURIANPAY_QR, "https://docs.durianpay.id/reference/generate-qris.md"],
        notes: &[DURIANPAY_PATH, DURIANPAY_HEADERS],
        ..DURIANPAY
    },
    Profile {
        product: Product::Va,
        path: "/callback/v1.0/transfer-va/payment",
        shape: durianpay_va,
        sources: &[
            "https://docs.durianpay.id/docs/snap-virtual-account-notify-callback-handling",
            DURIANPAY_QR,
        ],
        notes: &[
            DURIANPAY_PATH,
            DURIANPAY_HEADERS,
            "The retry times are those of the QRIS page.",
        ],
        ..DURIANPAY
    },
    Profile {
        shape: winpay_qris,
        sources: &[WINPAY_QR, WINPAY_SIGNATURE],
        notes: &["Winpay gives 3 attempts and no interval: the waits are Latih's."],
        ..WINPAY
    },
    Profile {
        product: Product::Va,
        path: VA,
        without: &["CHANNEL-ID"],
        shape: winpay_va,
        sources: &[WINPAY_VA, WINPAY_SIGNATURE],
        notes: &[
            "Winpay posts to the exact address you register: name yours in callback_urls.",
            "Winpay gives 3 attempts and no interval: the waits are Latih's.",
        ],
        ..WINPAY
    },
    Profile {
        shape: faspay_qris,
        sources: &[
            "https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-qris",
            FASPAY_SIGNATURE,
        ],
        notes: &["Headers and retry times are not clearly stated: Latih's default."],
        ..FASPAY
    },
    Profile {
        product: Product::Va,
        path: VA,
        shape: faspay_va,
        sources: &[
            "https://docs.faspay.co.id/merchant-integration/api-reference-1/snap/snap-virtual-account.md",
            FASPAY_SIGNATURE,
        ],
        notes: &[
            "The body is that of a dynamic virtual account.",
            "Headers and retry times are not clearly stated: Latih's default.",
        ],
        ..FASPAY
    },
    Profile {
        path: "/api/v1.0/qr/qr-mpm-notify",
        shape: nicepay_qris,
        open_ms: Some(5 * MINUTE),
        sources: &[NICEPAY_QR, "https://docs.nicepay.co.id/nicepay-api-snap-registration-qris.md"],
        notes: &[
            "The signature covers neither the body nor the path.",
            "Retry times are not stated: Latih's default.",
            NICEPAY_KEY,
            NICEPAY_TABLE,
        ],
        ..NICEPAY
    },
    Profile {
        product: Product::Va,
        path: "/api/v1.0/transfer-va/payment",
        shape: nicepay_va,
        sources: &[NICEPAY_VA],
        notes: &[
            "The signature covers neither the body nor the path.",
            "Retry times are not stated: Latih's default.",
            NICEPAY_KEY,
            NICEPAY_TABLE,
        ],
        ..NICEPAY
    },
];
