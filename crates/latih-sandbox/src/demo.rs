//! A small, correct merchant app: the other side of the sandbox. Like
//! `Sandbox` it has no input or output.

use crate::config::url_path;
use crate::core::push_bounded;
use crate::{
    time, ConfigError, Delivery, DeliveryResult, Headers, Millis, Money, Product, Request,
    Response, Sandbox, Signing,
};
use latih_core::{
    sign_hmac, sign_rsa, Callback, Signed, TokenRequest, TokenVerifier, Verifier, VerifyError,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fmt;

const TOKEN_PATH: &str = "/v1.0/access-token/b2b";
const TOKEN_SECONDS: u64 = 900;
const MAX_TOKENS: usize = 10;
const MAX_ORDERS: usize = 100;
const MERCHANT_ID: &str = "LATIH-DEMO";
/// Padded to 8 characters with spaces (A11).
const PARTNER_SERVICE_ID: &str = "   12345";
const CUSTOMER_NAME: &str = "Latih Demo Customer";
/// What every customer owes when the bank asks about a bill.
const BILL: &str = "25000.00";
/// Both end in an even digit, so they exist (A23).
const SOURCE_ACCOUNT: &str = "1000000000";
const BENEFICIARY_ACCOUNT: &str = "2000000002";

/// The values a merchant app holds. It has no `Debug`, as it holds secrets.
#[derive(Clone, Serialize, Deserialize)]
pub struct DemoConfig {
    pub client_id: String,
    pub client_secret: String,
    /// The app's own RSA private key, PEM.
    pub private_key: String,
    /// Latih's RSA public key, PEM.
    pub provider_public_key: String,
    /// How Latih signs its calls to the app.
    pub callback_signing: Signing,
}

/// Something the app asks the provider to do. Amounts are like `10000.00`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DemoAction {
    CreateQris { amount: String },
    QueryQris { reference_no: String },
    CreateVa { amount: String },
    QueryVa { customer_no: String },
    CreateDebit { amount: String },
    QueryDebit { reference_no: String },
    CreateTransfer { amount: String },
    QueryTransfer { reference_no: String },
}

/// What the app expects to be paid, or to see settled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoOrder {
    pub product: Product,
    /// The app's own reference.
    pub partner_reference_no: String,
    /// The provider's reference or virtual account number, once known.
    pub reference_no: Option<String>,
    pub amount: String,
    /// How many times the order was credited. A correct app stays at 0 or 1.
    pub credits: u32,
}

pub struct DemoApp {
    config: DemoConfig,
    rsa: Verifier,
    hmac: Verifier,
    provider: TokenVerifier,
    /// The provider's token for this app's requests.
    token: Option<String>,
    /// Tokens this app gave the provider, and when each expires.
    issued: VecDeque<(String, Millis)>,
    orders: VecDeque<DemoOrder>,
    counter: u64,
    /// The mistakes of a careless app, on purpose: no signature check, and a
    /// credit for every notice.
    buggy: bool,
}

impl fmt::Debug for DemoApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DemoApp")
            .field("client_id", &self.config.client_id)
            .field("orders", &self.orders)
            .finish_non_exhaustive()
    }
}

impl DemoApp {
    pub fn new(config: DemoConfig) -> Result<DemoApp, ConfigError> {
        let public = &config.provider_public_key;
        let rsa = Verifier::rsa(public, None).map_err(ConfigError::ProviderPublicKey)?;
        let provider = TokenVerifier::new(&config.client_id, public, None)
            .map_err(ConfigError::ProviderPublicKey)?;
        let hmac =
            Verifier::hmac(&config.client_secret, None).map_err(ConfigError::ClientSecret)?;
        sign_rsa(&config.private_key, "check").map_err(ConfigError::AppPrivateKey)?;
        Ok(DemoApp {
            config,
            rsa,
            hmac,
            provider,
            token: None,
            issued: VecDeque::new(),
            orders: VecDeque::new(),
            counter: 0,
            buggy: false,
        })
    }

    /// Follows a change of the provider's callback signing.
    pub fn set_signing(&mut self, signing: Signing) {
        self.config.callback_signing = signing;
    }

    /// Makes the app skip the signature check and credit an order for every
    /// notice, to show why both checks matter.
    pub fn set_buggy(&mut self, buggy: bool) {
        self.buggy = buggy;
    }

    /// Oldest first.
    pub fn orders(&self) -> &VecDeque<DemoOrder> {
        &self.orders
    }

    /// Does `action` against a sandbox in the same process. The answer is the
    /// provider's, or its refusal to give a token.
    pub fn perform(&mut self, sandbox: &mut Sandbox, action: &DemoAction, now: Millis) -> Response {
        let (path, body, order) = self.describe(action, now);
        let mut response = match self.send(sandbox, path, &body, now) {
            Ok(response) | Err(response) => response,
        };
        // The token expired or the sandbox forgot it: get another, once.
        if token_refused(&response) {
            self.token = None;
            response = match self.send(sandbox, path, &body, now) {
                Ok(response) | Err(response) => response,
            };
        }
        if let Some(order) = order {
            self.keep(order, &response);
        }
        response
    }

    /// Answers a call from the provider.
    pub fn answer(&mut self, delivery: &Delivery, now: Millis) -> DeliveryResult {
        let path = url_path(&delivery.url).unwrap_or("/");
        let route = path.split('?').next().unwrap_or_default();
        if route.ends_with(TOKEN_PATH) {
            return self.give_token(delivery, now);
        }
        let services = [
            ("/v1.0/qr/qr-mpm-notify", "52"),
            ("/v1.0/transfer-va/inquiry", "24"),
            ("/v1.0/transfer-va/payment", "25"),
            ("/v1.0/debit/notify", "56"),
            ("/v1.0/transfer/notify", "00"),
        ];
        let Some((_, service)) = services.iter().find(|(end, _)| route.ends_with(end)) else {
            return reply("00", 404, 0, json!({}));
        };
        let checked = if self.buggy {
            Ok(json_of(&delivery.body))
        } else {
            self.verify(delivery, path, now)
        };
        let body = match checked {
            Ok(body) => body,
            Err((status, case)) => return reply(service, status, case, json!({})),
        };
        match *service {
            "24" => self.bill(&body),
            "25" => self.virtual_account_paid(&body),
            "00" => self.settle(service, &body, &body["additionalInfo"]),
            _ => self.settle(service, &body, &body),
        }
    }

    /// A number never used before by this app, digits only.
    fn number(&mut self, now: Millis) -> String {
        self.counter += 1;
        format!("{now}{:06}", self.counter % 1_000_000)
    }

    /// The path and body of an action, and the order it makes.
    fn describe(
        &mut self,
        action: &DemoAction,
        now: Millis,
    ) -> (&'static str, Value, Option<DemoOrder>) {
        let own = format!("demo-{}", self.number(now));
        let order = |product, amount: &String| {
            let (path, body) = create_request(product, &own, amount, now);
            let order = DemoOrder {
                product,
                partner_reference_no: own.clone(),
                reference_no: None,
                amount: amount.clone(),
                credits: 0,
            };
            (path, body, Some(order))
        };
        let query = |reference: &str, service: &str| json!({ "originalReferenceNo": reference, "serviceCode": service });
        match action {
            DemoAction::CreateQris { amount } => order(Product::Qris, amount),
            DemoAction::QueryQris { reference_no } => {
                ("/v1.0/qr/qr-mpm-query", query(reference_no, "47"), None)
            }
            DemoAction::CreateVa { amount } => order(Product::Va, amount),
            DemoAction::QueryVa { customer_no } => (
                "/v1.0/transfer-va/status",
                json!({
                    "partnerServiceId": PARTNER_SERVICE_ID,
                    "customerNo": customer_no,
                    "virtualAccountNo": format!("{PARTNER_SERVICE_ID}{customer_no}"),
                }),
                None,
            ),
            DemoAction::CreateDebit { amount } => order(Product::Debit, amount),
            DemoAction::QueryDebit { reference_no } => {
                ("/v1.0/debit/status", query(reference_no, "54"), None)
            }
            DemoAction::CreateTransfer { amount } => order(Product::Transfer, amount),
            DemoAction::QueryTransfer { reference_no } => {
                ("/v1.0/transfer/status", query(reference_no, "17"), None)
            }
        }
    }

    /// Sends a signed request, first getting a token if there is none. `Err`
    /// is the refusal to give one.
    fn send(
        &mut self,
        sandbox: &mut Sandbox,
        path: &str,
        body: &Value,
        now: Millis,
    ) -> Result<Response, Response> {
        if self.token.is_none() {
            let response = sandbox.handle(&self.token_request(now), now);
            let token = json_of(&response.body)["accessToken"]
                .as_str()
                .map(String::from);
            match token {
                Some(token) if response.status == 200 => self.token = Some(token),
                _ => return Err(response),
            }
        }
        Ok(sandbox.handle(&self.signed(path, body, now), now))
    }

    fn token_request(&self, now: Millis) -> Request {
        let client_id = &self.config.client_id;
        let timestamp = time::format(now);
        let string = format!("{client_id}|{timestamp}");
        // The key was checked in `new`, so signing does not fail.
        let signature = sign_rsa(&self.config.private_key, &string).unwrap_or_default();
        let mut headers = Headers::default();
        headers.push("Content-Type", "application/json");
        headers.push("X-TIMESTAMP", timestamp);
        headers.push("X-CLIENT-KEY", client_id.clone());
        headers.push("X-SIGNATURE", signature);
        Request {
            method: "POST".into(),
            path: TOKEN_PATH.into(),
            headers,
            body: br#"{"grantType":"client_credentials"}"#.to_vec(),
        }
    }

    /// A transaction request with the token, signed with HMAC.
    fn signed(&mut self, path: &str, body: &Value, now: Millis) -> Request {
        let body = body.to_string().into_bytes();
        let timestamp = time::format(now);
        let token = self.token.clone().unwrap_or_default();
        let request = latih_core::Request {
            method: "POST",
            path,
            body: &body,
        };
        let signature = Signed::Symmetric {
            request,
            access_token: &token,
        }
        .string_to_sign(&timestamp)
        .ok()
        .and_then(|s| sign_hmac(&self.config.client_secret, &s).ok())
        .unwrap_or_default();
        let mut headers = Headers::default();
        headers.push("Content-Type", "application/json");
        headers.push("Authorization", format!("Bearer {token}"));
        headers.push("X-TIMESTAMP", timestamp);
        headers.push("X-SIGNATURE", signature);
        headers.push("X-PARTNER-ID", self.config.client_id.clone());
        headers.push("X-EXTERNAL-ID", self.number(now));
        headers.push("CHANNEL-ID", "95221");
        Request {
            method: "POST".into(),
            path: path.into(),
            headers,
            body,
        }
    }

    /// Records an order, unless the provider refused to make it.
    fn keep(&mut self, mut order: DemoOrder, response: &Response) {
        if (400..500).contains(&response.status) {
            return;
        }
        let body = json_of(&response.body);
        order.reference_no = body["referenceNo"]
            .as_str()
            .or_else(|| body["virtualAccountData"]["virtualAccountNo"].as_str())
            .map(String::from);
        push_bounded(&mut self.orders, order, MAX_ORDERS);
    }

    /// The token the provider needs to call this app in HMAC mode.
    fn give_token(&mut self, delivery: &Delivery, now: Millis) -> DeliveryResult {
        let header = |name| delivery.headers.get(name);
        let request = TokenRequest {
            client_id: header("X-CLIENT-KEY").unwrap_or_default(),
            timestamp: header("X-TIMESTAMP"),
            signature: header("X-SIGNATURE"),
        };
        let seconds = i64::try_from(now / 1000).unwrap_or(i64::MAX);
        if self
            .provider
            .verify_token_request(&request, seconds)
            .is_err()
        {
            return reply("73", 401, 0, json!({}));
        }
        let label = format!("demo-token:{}", self.number(now));
        let token: String = sign_hmac(&self.config.client_secret, &label)
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(40)
            .collect();
        let expires = now.saturating_add(TOKEN_SECONDS * 1000);
        push_bounded(&mut self.issued, (token.clone(), expires), MAX_TOKENS);
        let body = json!({
            "accessToken": token,
            "tokenType": "Bearer",
            "expiresIn": TOKEN_SECONDS.to_string(),
        });
        reply("73", 200, 0, body)
    }

    /// The signed body of a call, or the HTTP status and case to refuse it.
    fn verify(&self, delivery: &Delivery, path: &str, now: Millis) -> Result<Value, (u16, u8)> {
        let verifier = match self.config.callback_signing {
            Signing::Rsa => &self.rsa,
            Signing::Hmac => &self.hmac,
        };
        let authorization = delivery.headers.get("Authorization");
        let callback = Callback {
            method: &delivery.method,
            path,
            timestamp: delivery.headers.get("X-TIMESTAMP"),
            signature: delivery.headers.get("X-SIGNATURE"),
            authorization,
            body: &delivery.body,
        };
        let verified = verifier.verify(&callback).map_err(|error| match error {
            VerifyError::MissingToken => (401, 1),
            VerifyError::MalformedBody => (400, 0),
            _ => (401, 0),
        })?;
        // The token is looked up only after the signature is right.
        if self.config.callback_signing == Signing::Hmac {
            let live = verified.access_token.is_some_and(|token| {
                self.issued
                    .iter()
                    .any(|(t, expires)| *t == token && *expires > now)
            });
            if !live {
                return Err((401, 1));
            }
        }
        Ok(json_of(&verified.body))
    }

    /// The order named by a signed body. Every reference in it must be that
    /// order's: a provider may use one key for all its merchants, and another
    /// merchant can copy our own reference, but not the provider's.
    fn order(&mut self, body: &Value) -> Option<&mut DemoOrder> {
        let trx_id = body["trxId"].as_str();
        let own = [
            body["originalPartnerReferenceNo"].as_str(),
            trx_id,
            // It names the order only for a bill, which has no `trxId`.
            body["paymentRequestId"]
                .as_str()
                .filter(|_| trx_id.is_none()),
        ];
        let theirs = [
            body["originalReferenceNo"].as_str(),
            body["virtualAccountNo"].as_str(),
        ];
        self.orders.iter_mut().find(|order| {
            let mine = order.partner_reference_no.as_str();
            // Unknown if the answer to the create request was lost.
            let provider = order.reference_no.as_deref();
            let mut given = own
                .iter()
                .map(|r| (r, Some(mine)))
                .chain(theirs.iter().map(|r| (r, provider)))
                .filter_map(|(r, expected)| Some((*r)? == expected?))
                .peekable();
            given.peek().is_some() && given.all(|same| same)
        })
    }

    /// Credits the order once, if `amount` is what it expects. A repeat is a
    /// success that changes nothing (A7).
    fn credit(&mut self, body: &Value, amount: &Value) -> Result<(), (u16, u8)> {
        let buggy = self.buggy;
        let order = self.order(body).ok_or((404, 1))?;
        let paid = amount["value"].as_str().and_then(Money::parse);
        if amount["currency"] != "IDR" || paid.is_none() || paid != Money::parse(&order.amount) {
            return Err((404, 13));
        }
        if order.credits == 0 || buggy {
            order.credits = order.credits.saturating_add(1);
        }
        Ok(())
    }

    /// A notification whose status is in `state`.
    fn settle(&mut self, service: &str, body: &Value, state: &Value) -> DeliveryResult {
        let done = if state["latestTransactionStatus"] == "00" {
            self.credit(body, &body["amount"])
        } else {
            self.order(body).map(|_| ()).ok_or((404, 1))
        };
        match done {
            Ok(()) => reply(service, 200, 0, json!({})),
            Err((status, case)) => reply(service, status, case, json!({})),
        }
    }

    /// The bank asks what a customer owes.
    fn bill(&mut self, body: &Value) -> DeliveryResult {
        let Some(id) = body["inquiryRequestId"].as_str() else {
            return reply("24", 400, 2, json!({}));
        };
        if self.order(&json!({ "paymentRequestId": id })).is_none() {
            let order = DemoOrder {
                product: Product::Va,
                partner_reference_no: id.into(),
                reference_no: None,
                amount: BILL.into(),
                credits: 0,
            };
            push_bounded(&mut self.orders, order, MAX_ORDERS);
        }
        let data = json!({
            "inquiryStatus": "00",
            "partnerServiceId": body["partnerServiceId"],
            "customerNo": body["customerNo"],
            "virtualAccountNo": body["virtualAccountNo"],
            "virtualAccountName": CUSTOMER_NAME,
            "inquiryRequestId": id,
            "totalAmount": { "value": BILL, "currency": "IDR" },
            "virtualAccountTrxType": "C",
        });
        reply("24", 200, 0, json!({ "virtualAccountData": data }))
    }

    /// The virtual account payment (25), which is a success by being sent.
    fn virtual_account_paid(&mut self, body: &Value) -> DeliveryResult {
        if let Err((status, case)) = self.credit(body, &body["paidAmount"]) {
            return reply("25", status, case, json!({}));
        }
        let mut data = json!({
            "virtualAccountName": CUSTOMER_NAME,
            "paymentFlagStatus": "00",
        });
        for name in [
            "partnerServiceId",
            "customerNo",
            "virtualAccountNo",
            "virtualAccountName",
            "trxId",
            "paymentRequestId",
        ] {
            if let Some(value) = body.get(name) {
                data[name] = value.clone();
            }
        }
        reply("25", 200, 0, json!({ "virtualAccountData": data }))
    }
}

/// The request that makes a payment of `product`: its path and body. `own` is
/// the app's reference.
pub(crate) fn create_request(
    product: Product,
    own: &str,
    amount: &str,
    now: Millis,
) -> (&'static str, Value) {
    let money = json!({ "value": amount, "currency": "IDR" });
    match product {
        Product::Qris => (
            "/v1.0/qr/qr-mpm-generate",
            json!({
                "partnerReferenceNo": own,
                "amount": money,
                "merchantId": MERCHANT_ID,
            }),
        ),
        Product::Va => (
            "/v1.0/transfer-va/create-va",
            json!({
                "partnerServiceId": PARTNER_SERVICE_ID,
                "virtualAccountName": CUSTOMER_NAME,
                "trxId": own,
                "totalAmount": money,
                "virtualAccountTrxType": "C",
            }),
        ),
        Product::Debit => (
            "/v1.0/debit/payment-host-to-host",
            json!({
                "partnerReferenceNo": own,
                "amount": money,
                "merchantId": MERCHANT_ID,
            }),
        ),
        Product::Transfer => (
            "/v1.0/transfer-intrabank",
            json!({
                "partnerReferenceNo": own,
                "amount": money,
                "beneficiaryAccountNo": BENEFICIARY_ACCOUNT,
                "sourceAccountNo": SOURCE_ACCOUNT,
                "transactionDate": time::format(now),
            }),
        ),
    }
}

/// `Null` if the bytes are not JSON.
fn json_of(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_default()
}

fn token_refused(response: &Response) -> bool {
    response.status == 401
        && json_of(&response.body)["responseCode"]
            .as_str()
            .is_some_and(|code| code.ends_with("01"))
}

/// An answer with a SNAP response code. `body` is a JSON object.
fn reply(service: &str, status: u16, case: u8, mut body: Value) -> DeliveryResult {
    body["responseCode"] = format!("{status}{service}{case:02}").into();
    body["responseMessage"] = if status < 300 {
        "Successful"
    } else {
        "Refused"
    }
    .into();
    DeliveryResult::Answer {
        status,
        body: body.to_string().into_bytes(),
    }
}
