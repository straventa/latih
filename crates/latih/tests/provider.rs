//! `--provider` on `check`, and `latih providers`, with the example app.

mod common;

use common::*;
use latih_core::{Callback, TokenRequest, TokenVerifier, Verifier};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// A folder set up for `check`, and the example app running in it. `signing`
/// stays in latih.toml only if `keep` is set.
fn project(name: &str, signing: &str, keep: bool) -> (PathBuf, Running) {
    let dir = folder(name);
    let latih_port = free_port();
    init(&dir, &[]);
    let (app, app_port) = app(&dir, latih_port, signing, "");
    let line = if keep {
        format!("signing = \"{signing}\"")
    } else {
        String::new()
    };
    edit(&dir, "127.0.0.1:3000", &format!("127.0.0.1:{app_port}"));
    edit(&dir, "# reconcile_path", "reconcile_path");
    edit(&dir, "port = 8520", &format!("port = {latih_port}"));
    edit(&dir, "# signing = \"rsa\"", &line);
    (dir, app)
}

fn edit(dir: &Path, from: &str, to: &str) {
    let path = dir.join("latih.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{from}");
    std::fs::write(path, text.replace(from, to)).unwrap();
}

fn top(dir: &Path, line: &str) {
    edit(dir, "app_url", &format!("{line}\napp_url"));
}

fn json_check(dir: &Path, args: &[&str]) -> (i32, Value) {
    let mut all = vec!["check", "--format", "json"];
    all.extend(args);
    let done = latih(dir, &all, &[]);
    let report = serde_json::from_str(&done.out)
        .unwrap_or_else(|_| panic!("no report: {}{}", done.out, done.err));
    (done.code, report)
}

#[test]
fn the_report_names_the_provider_and_says_it_is_unofficial() {
    let (dir, _app) = project("midtrans", "rsa", true);
    for product in ["qris", "va", "ewallet"] {
        let (code, report) = json_check(&dir, &["--provider", "midtrans", "--product", product]);
        assert_eq!(code, 0, "{report}");
        assert_eq!(report["provider"], "midtrans");
        let notice = report["provider_notice"].as_str().unwrap();
        assert!(notice.contains("Unofficial"), "{notice}");
        assert!(report.get("provider_note").is_none());
    }
    let text = latih(&dir, &["check", "--provider", "midtrans"], &[]);
    assert!(text
        .out
        .starts_with("provider: midtrans. Unofficial midtrans"));
    let junit = latih(
        &dir,
        &["check", "--provider", "midtrans", "--format", "junit"],
        &[],
    );
    assert!(
        junit.out.contains("midtrans: Unofficial midtrans"),
        "{}",
        junit.out
    );

    let (_, plain) = json_check(&dir, &[]);
    assert!(plain.get("provider").is_none());
    let text = latih(&dir, &["check"], &[]);
    assert!(!text.out.contains("provider"), "{}", text.out);
}

#[test]
fn the_flag_beats_the_file() {
    let (dir, _app) = project("flag-wins", "rsa", true);
    top(&dir, "provider = \"durianpay\"");
    // Durianpay posts to another path, which the example app does not have.
    let (code, report) = json_check(&dir, &[]);
    assert_eq!((code, &report["provider"]), (1, &json!("durianpay")));
    let (code, report) = json_check(&dir, &["--provider", "midtrans"]);
    assert_eq!((code, &report["provider"]), (0, &json!("midtrans")));
}

#[test]
fn callback_urls_beat_the_profile() {
    // By the SNAP path, and by the provider's own.
    let ours = "/v1.0/qr/qr-mpm-notify";
    for (name, key) in [
        ("own-url", ours),
        ("own-url-theirs", "/callback/v1.0/qr/qr-mpm-notify"),
    ] {
        own_url(name, key, ours);
    }
}

fn own_url(name: &str, key: &str, served: &str) {
    let (dir, _app) = project(name, "rsa", true);
    let toml = std::fs::read_to_string(dir.join("latih.toml")).unwrap();
    let app = toml.split("app_url = \"").nth(1).unwrap();
    let app = app.split('"').next().unwrap().to_string();
    edit(
        &dir,
        "# [callback_urls]",
        &format!("[callback_urls]\n\"{key}\" = \"{app}{served}\""),
    );
    let (_, report) = json_check(&dir, &["--provider", "durianpay"]);
    // The app is now reached: it refuses what it does not understand, rather
    // than not knowing the path.
    let paid = &report["results"][0];
    assert!(
        paid["detail"].as_str().unwrap().contains("4045201"),
        "{paid}"
    );
    // So the hint is about the order, not the path, and explain cannot help.
    let hint = paid["hint"].as_str().unwrap();
    assert!(
        hint.contains("the order") && !hint.contains("[callback_urls]"),
        "{paid}"
    );
    assert!(paid.get("explain").is_none(), "{paid}");
}

#[test]
fn the_signing_of_the_file_wins_and_is_said() {
    let (dir, _app) = project("own-signing", "rsa", true);
    let (code, report) = json_check(&dir, &["--provider", "doku", "--product", "ewallet"]);
    let note = report["provider_note"].as_str().unwrap();
    assert!(
        note.contains("signing = \"rsa\"") && note.contains("hmac"),
        "{note}"
    );
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["results"][0]["scenario"], "paid");
    assert_eq!(report["results"][0]["status"], "pass", "{report}");
    let forged = report["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["scenario"] == "forged-token")
        .unwrap();
    assert_eq!(forged["status"], "skipped");
}

#[test]
fn without_signing_in_the_file_the_provider_decides() {
    let (dir, _app) = project("their-signing", "hmac", false);
    let (_, report) = json_check(&dir, &["--provider", "doku", "--product", "ewallet"]);
    assert!(report.get("provider_note").is_none());
    let forged = report["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["scenario"] == "forged-token")
        .unwrap();
    assert_eq!(forged["status"], "pass", "{report}");
}

#[test]
fn a_signature_without_the_body_skips_what_it_cannot_show() {
    let (dir, _app) = project("nicepay", "rsa", true);
    let (_, report) = json_check(&dir, &["--provider", "nicepay"]);
    let found: Vec<_> = report["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            let scenario = row["scenario"].as_str().unwrap();
            ["raw-body", "tampered-body", "wrong-path"].contains(&scenario)
        })
        .collect();
    assert_eq!(found.len(), 3, "{report}");
    for row in found {
        assert_eq!(row["status"], "skipped", "{row}");
        assert!(row["detail"].as_str().unwrap().contains("neither"), "{row}");
    }
}

#[test]
fn all_gives_a_line_each_and_a_failure_outranks() {
    let (dir, _app) = project("all", "rsa", true);
    // The example app has Latih's paths only: durianpay and nicepay, which post
    // elsewhere, fail; the others pass.
    let (code, report) = json_check(&dir, &["--provider", "all"]);
    let rows: Vec<_> = report["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["provider"].as_str().unwrap(),
                p["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("midtrans", "pass"),
            ("durianpay", "fail"),
            ("winpay", "pass"),
            ("faspay", "pass"),
            ("nicepay", "fail"),
        ],
        "{report}"
    );
    assert_eq!(report["not_covered"], json!(["bca", "doku"]));
    assert_eq!(code, 1);

    // DOKU signs another way than the app: not checked, not failed.
    let done = latih(
        &dir,
        &["check", "--provider", "all", "--product", "ewallet"],
        &[],
    );
    assert_eq!(done.code, 2, "{}{}", done.out, done.err);
    let line = done.out.lines().find(|l| l.contains("doku")).unwrap();
    assert!(
        line.contains("not checked") && line.contains("hmac"),
        "{line}"
    );
    assert!(done.out.contains("Unofficial"));
    assert!(done.out.contains("0 providers failed, 1 not checked"));
}

#[test]
fn an_unknown_name_lists_the_known_ones() {
    let dir = folder("unknown-provider");
    init(&dir, &[]);
    for command in ["check", "up"] {
        let done = latih(&dir, &[command, "--provider", "nobody"], &[]);
        assert_eq!(done.code, 2);
        let known = "bca, midtrans, doku, durianpay, winpay, faspay, nicepay";
        assert!(done.err.contains(known), "{}", done.err);
    }
    let done = latih(&dir, &["up", "--provider", "all"], &[]);
    assert_eq!(done.code, 2);
    assert!(done.err.contains("`latih check` only"), "{}", done.err);
}

#[test]
fn an_unsupported_product_is_never_a_pass() {
    let dir = folder("unsupported-product");
    init(&dir, &[]);
    for args in [
        ["bca", "qris"],
        ["doku", "qris"],
        ["midtrans", "transfer"],
        ["all", "transfer"],
    ] {
        let done = latih(
            &dir,
            &["check", "--provider", args[0], "--product", args[1]],
            &[],
        );
        assert_eq!(done.code, 2, "{args:?}: {}", done.out);
        assert!(done.out.is_empty(), "{}", done.out);
        assert!(done.err.contains("nothing was checked"), "{}", done.err);
    }
}

#[test]
fn providers_lists_each_with_its_sources() {
    let dir = folder("providers");
    let done = latih(&dir, &["providers"], &[]);
    assert_eq!(done.code, 0, "{}", done.err);
    for text in [
        "bca",
        "midtrans",
        "doku",
        "durianpay",
        "winpay",
        "faspay",
        "nicepay",
        "Unofficial",
        "products  qris, va, ewallet",
        "signing   hmac",
        "https://docs.midtrans.com/reference/payment-notification-api",
        "TEST - NOT A PAYMENT",
    ] {
        assert!(done.out.contains(text), "{text}: {}", done.out);
    }
}

/// One callback as it arrived. Header names are in lower case.
#[derive(Clone)]
struct Received {
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Received {
    fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

/// An app that keeps what it is sent: the routes of `check`, and success for
/// any callback. The thread ends with the test.
fn stub() -> (u16, Arc<Mutex<Vec<Received>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = Arc::new(Mutex::new(Vec::new()));
    let kept = received.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let kept = kept.clone();
            std::thread::spawn(move || {
                stream.set_read_timeout(Some(LIMIT)).unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split(' ').nth(1).unwrap().to_string();
                let mut headers = Vec::new();
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    let Some((name, value)) = line.trim_end().split_once(':') else {
                        break;
                    };
                    headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
                }
                let mut one = Received {
                    path,
                    headers,
                    body: Vec::new(),
                };
                let length = one.header("content-length").and_then(|l| l.parse().ok());
                one.body = vec![0; length.unwrap_or(0)];
                reader.read_exact(&mut one.body).unwrap();
                let answer = match one.path.as_str() {
                    "/latih/create" => json!({
                        "partnerReferenceNo": "p1",
                        "referenceNo": "   123451",
                        "amount": "10000.00",
                    }),
                    "/latih/probe" => json!({ "credits": 1 }),
                    "/v1.0/access-token/b2b" => {
                        json!({ "accessToken": "stub-token", "expiresIn": "900" })
                    }
                    path => {
                        let service = if path.contains("/qr/") {
                            "52"
                        } else if path.contains("/debit/") {
                            "56"
                        } else {
                            "25"
                        };
                        let code = format!("200{service}00");
                        kept.lock().unwrap().push(one.clone());
                        json!({ "responseCode": code })
                    }
                }
                .to_string();
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
                // `check` may have gone already.
                let _ = reader.get_mut().write_all(reply.as_bytes());
            });
        }
    });
    (port, received)
}

#[derive(Clone, Copy, PartialEq)]
enum Signed {
    Rsa,
    Hmac,
    /// RSA over `clientId|X-TIMESTAMP`.
    ClientKey,
}

fn verify(dir: &Path, signed: Signed, got: &Received) {
    let key = |name: &str| {
        let text = std::fs::read_to_string(dir.join(".latih").join(name)).unwrap();
        text.trim_end().to_string()
    };
    let public = key("provider_public.pem");
    let timestamp = got.header("x-timestamp");
    let signature = got.header("x-signature");
    if signed == Signed::ClientKey {
        let client_id = key("client_id");
        assert_eq!(got.header("x-client-key"), Some(client_id.as_str()));
        let request = TokenRequest {
            client_id: &client_id,
            timestamp,
            signature,
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        TokenVerifier::new(&client_id, &public, None)
            .unwrap()
            .verify_token_request(&request, now.as_secs() as i64)
            .unwrap();
        return;
    }
    let verifier = match signed {
        Signed::Hmac => Verifier::hmac(&key("client_secret"), None),
        _ => Verifier::rsa(&public, None),
    };
    verifier
        .unwrap()
        .verify(&Callback {
            method: "POST",
            path: &got.path,
            timestamp,
            signature,
            authorization: got.header("authorization"),
            body: &got.body,
        })
        .unwrap();
}

fn sorted(names: &str) -> Vec<&str> {
    let mut names: Vec<_> = names.split_whitespace().collect();
    names.sort_unstable();
    names
}

fn fields(value: &Value) -> Vec<&str> {
    let object = value.as_object();
    let mut names: Vec<_> = object
        .into_iter()
        .flatten()
        .map(|(n, _)| n.as_str())
        .collect();
    names.sort_unstable();
    names
}

/// What `check` itself sends, which it builds apart from `up`.
#[test]
fn check_sends_each_providers_callback() {
    use Signed::{ClientKey, Hmac, Rsa};
    const PLAIN: &str = "x-timestamp x-partner-id x-external-id channel-id x-signature";
    const NO_CHANNEL: &str = "x-timestamp x-partner-id x-external-id x-signature";
    const TOKEN: &str =
        "x-timestamp x-partner-id x-external-id channel-id x-signature authorization";
    const KEY: &str = "x-timestamp x-client-key x-signature";
    const QR: &str = "/v1.0/qr/qr-mpm-notify";
    const VA: &str = "/v1.0/transfer-va/payment";
    const DEBIT: &str = "/v1.0/debit/notify";
    const NUMBER: &str =
        "partnerServiceId customerNo virtualAccountNo trxId paymentRequestId paidAmount";
    let qr = "originalReferenceNo originalPartnerReferenceNo latestTransactionStatus \
              transactionStatusDesc amount additionalInfo";
    let debit = "originalReferenceNo originalPartnerReferenceNo originalExternalId \
                 latestTransactionStatus transactionStatusDesc amount createdTime finishedTime \
                 additionalInfo";
    let va = |more: &str| format!("{NUMBER} {more}");
    // provider, product, path, signing, headers, CHANNEL-ID, body, additionalInfo
    #[rustfmt::skip]
    let cases = [
        ("bca", "va", "/openapi/v1.0/transfer-va/payment", Rsa, PLAIN, "95231",
            va("trxDateTime channelCode flagAdvise referenceNo"), ""),
        ("midtrans", "qris", QR, Rsa, NO_CHANNEL, "", qr.into(), "qris"),
        ("midtrans", "va", VA, Rsa, NO_CHANNEL, "", va("additionalInfo"),
            "paymentFlagStatus bank merchantId paidTime"),
        ("midtrans", "ewallet", DEBIT, Rsa, PLAIN, "95221", debit.into(), "userPaymentDetails"),
        ("doku", "va", VA, Hmac, TOKEN, "95221",
            va("virtualAccountName trxDateTime additionalInfo"), "channel"),
        ("doku", "ewallet", DEBIT, Hmac, TOKEN, "95221",
            "originalReferenceNo originalPartnerReferenceNo originalExternalId \
             latestTransactionStatus transactionStatusDesc amount additionalInfo".into(),
            "channelId channel accountType custIdMerchant paymentType"),
        ("durianpay", "qris", "/callback/v1.0/qr/qr-mpm-notify", Rsa, PLAIN, "95221",
            "originalReferenceNo latestTransactionStatus transactionStatusDesc amount \
             additionalInfo".into(),
            "terminalID externalStoreId rrn issuerName isLive createdTime paidTime updatedTime \
             failureReason customerInfo"),
        ("durianpay", "va", "/callback/v1.0/transfer-va/payment", Rsa, PLAIN, "95221",
            va("trxDateTime additionalInfo"),
            "latestTransactionStatus transactionStatusDesc bankCode payerBank payerName \
             expiredDate customerInfo failureReason"),
        ("winpay", "qris", QR, Rsa, PLAIN, "95221",
            "originalReferenceNo originalPartnerReferenceNo latestTransactionStatus amount \
             additionalInfo".into(),
            "channel contractId brandName rrn buyerRef nmid terminalId feeAmount nettAmount"),
        ("winpay", "va", VA, Rsa, NO_CHANNEL, "",
            va("virtualAccountName trxDateTime additionalInfo"), "contractId channel"),
        ("faspay", "qris", QR, Rsa, PLAIN, "95221", qr.into(),
            "paymentDate channelCode merchantId"),
        ("faspay", "va", VA, Rsa, PLAIN, "95221", va("additionalInfo"),
            "paymentDate channelCode merchantId latestTransactionStatus transactionStatusDesc"),
        ("nicepay", "qris", "/api/v1.0/qr/qr-mpm-notify", ClientKey, KEY, "",
            format!("{qr} externalStoreId"), "transactionDateTime paymentTrxSn userId"),
        ("nicepay", "va", "/api/v1.0/transfer-va/payment", ClientKey, KEY, "",
            va("virtualAccountName trxDateTime additionalInfo"),
            "bankCd goodsNm vacctValidDt vacctValidTm"),
    ];

    let dir = folder("check-sends");
    init(&dir, &[]);
    let (port, received) = stub();
    edit(&dir, "127.0.0.1:3000", &format!("127.0.0.1:{port}"));
    edit(&dir, "port = 8520", &format!("port = {}", free_port()));
    for (provider, product, path, signed, headers, channel, body, info) in cases {
        received.lock().unwrap().clear();
        let (_, report) = json_check(&dir, &["--provider", provider, "--product", product]);
        let who = format!("{provider} {product}");
        assert_eq!(report["results"][0]["status"], "pass", "{who}: {report}");
        // `paid` is the first scenario.
        let got = received.lock().unwrap()[0].clone();
        assert_eq!(got.path, path, "{who}");
        let mut names: Vec<_> = got
            .headers
            .iter()
            .map(|(n, _)| n.as_str())
            .filter(|n| n.starts_with("x-") || ["channel-id", "authorization"].contains(n))
            .collect();
        names.sort_unstable();
        assert_eq!(names, sorted(headers), "{who}");
        assert_eq!(got.header("channel-id").unwrap_or(""), channel, "{who}");
        verify(&dir, signed, &got);
        let sent = got.json();
        assert_eq!(fields(&sent), sorted(&body), "{who}");
        assert_eq!(fields(&sent["additionalInfo"]), sorted(info), "{who}");
        let amount = json!({ "value": "10000.00", "currency": "IDR" });
        let money = sent.get("amount").unwrap_or(&sent["paidAmount"]);
        assert_eq!(money, &amount, "{who}");
        // `raw-body` is next, where the signature covers the body.
        if signed != ClientKey {
            assert_eq!(report["results"][1]["status"], "pass", "{who}: {report}");
            let raw = received.lock().unwrap()[1].clone();
            verify(&dir, signed, &raw);
            let text = String::from_utf8(raw.body.clone()).unwrap();
            assert!(text.contains(r#""a\/b/c é \u00e9""#), "{who}: {text}");
            let extra = format!("{info} latihRawBody");
            assert_eq!(
                fields(&raw.json()["additionalInfo"]),
                sorted(&extra),
                "{who}"
            );
        }
    }
}

#[test]
fn a_new_project_uses_the_providers_signing() {
    let dir = folder("init-signing");
    init(&dir, &[]);
    let (port, received) = stub();
    edit(&dir, "127.0.0.1:3000", &format!("127.0.0.1:{port}"));
    edit(&dir, "port = 8520", &format!("port = {}", free_port()));
    let (_, report) = json_check(&dir, &["--provider", "doku", "--product", "va"]);
    assert!(report.get("provider_note").is_none(), "{report}");
    verify(&dir, Signed::Hmac, &received.lock().unwrap()[0]);
}

/// The demo app answers in Latih's default; an address set while `up` runs
/// gets the provider's shape.
#[test]
fn an_address_set_later_gets_the_providers_callback() {
    let dir = folder("later-address");
    init(&dir, &[]);
    edit(&dir, "app_url", "provider = \"nicepay\"\n# app_url");
    let (_up, latih_port) = up(&dir);
    let (stub_port, received) = stub();
    let pay = || {
        let sample = json!({ "type": "sample", "product": "qris" });
        assert_eq!(post(latih_port, "/_latih/command", &sample).0, 200);
        let payments = view(latih_port)["payments"].clone();
        let newest = payments.as_array().unwrap().iter();
        let unpaid = newest
            .filter(|p| p["status"] != "00")
            .map(|p| p["reference_no"].clone())
            .next()
            .unwrap();
        let pay = json!({ "type": "qris", "action": "pay", "reference_no": unpaid });
        assert_eq!(post(latih_port, "/_latih/command", &pay).0, 200);
    };
    let wait = |ready: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < LIMIT, "no callback in time");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };

    pay();
    wait(&|| {
        view(latih_port)
            .to_string()
            .contains("/v1.0/qr/qr-mpm-notify")
    });
    assert!(!view(latih_port).to_string().contains("/api/v1.0/qr"));

    let url = json!({ "url": format!("http://127.0.0.1:{stub_port}") });
    assert_eq!(post(latih_port, "/_latih/target", &url).0, 200);
    pay();
    wait(&|| !received.lock().unwrap().is_empty());
    let got = received.lock().unwrap()[0].clone();
    assert_eq!(got.path, "/api/v1.0/qr/qr-mpm-notify");
    assert_eq!(got.header("x-partner-id"), None);
    verify(&dir, Signed::ClientKey, &got);
}

#[test]
fn providers_says_what_is_not_confirmed() {
    let dir = folder("provider-notes");
    let out = latih(&dir, &["providers"], &[]).out;
    for text in [
        "CHANNEL-ID H2H",
        "default DH",
        "only X-SIGNATURE and X-TIMESTAMP",
        "URL set in its dashboard",
        "gaps between attempts",
        "optional at Midtrans",
        "sent by email",
        "header table",
    ] {
        assert!(out.contains(text), "{text}: {out}");
    }
}
