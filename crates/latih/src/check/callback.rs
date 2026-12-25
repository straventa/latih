//! Builds and signs the callbacks `check` sends, right or wrong on purpose.

use super::judge::Order;
use super::ProductArg;
use crate::client::{Answer, Client, SendError};
use crate::project::{self, Project};
use crate::server::now;
use latih_core::{sign_hmac, sign_rsa, Request, Signed};
use latih_sandbox::{timestamp, Signing};
use serde_json::{json, Value};
use std::future::Future;
use std::time::Duration;

const TOKEN_PATH: &str = "/v1.0/access-token/b2b";
/// How long the app has to answer a callback (A17).
const ANSWER_TIME: Duration = Duration::from_secs(5);

/// What is wrong with a callback on purpose.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Change {
    None,
    /// Signed with a key the app does not trust.
    OtherKey,
    NoSignature,
    EmptySignature,
    /// The amount is changed after signing.
    Body,
    /// Signed for another path.
    Path,
    /// Signed correctly, with another amount.
    Amount,
    Status(&'static str),
    UnknownToken,
}

/// A callback ready to send, as often as wanted.
pub struct Message {
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

pub struct Sender {
    client: Client,
    product: ProductArg,
    client_id: String,
    secret: String,
    provider_key: String,
    other_key: String,
    signing: Signing,
    url: String,
    token_url: String,
    token: Option<String>,
    sent: u64,
}

fn snap_path(product: ProductArg) -> &'static str {
    match product {
        ProductArg::Qris => "/v1.0/qr/qr-mpm-notify",
        ProductArg::Va => "/v1.0/transfer-va/payment",
        ProductArg::Ewallet => "/v1.0/debit/notify",
        ProductArg::Transfer => "/v1.0/transfer/notify",
    }
}

/// The path and query of a URL, which the signature covers.
fn path_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.find('/').map_or("/", |at| &rest[at..])
}

/// The amount plus one rupiah.
fn other_amount(amount: &str) -> Result<String, String> {
    let cents = amount
        .split_once('.')
        .filter(|(whole, part)| !whole.is_empty() && part.len() == 2)
        .and_then(|(whole, part)| format!("{whole}{part}").parse::<u64>().ok())
        .and_then(|cents| cents.checked_add(100))
        .ok_or("the create route gave an amount that is not like 10000.00")?;
    Ok(format!("{}.{:02}", cents / 100, cents % 100))
}

fn body(product: ProductArg, order: &Order, amount: &str, status: &str) -> Value {
    let money = json!({ "value": amount, "currency": "IDR" });
    let text = match status {
        "00" => "success",
        "03" => "pending",
        _ => "failed",
    };
    match product {
        ProductArg::Qris | ProductArg::Ewallet => json!({
            "originalReferenceNo": order.reference,
            "originalPartnerReferenceNo": order.partner,
            "latestTransactionStatus": status,
            "transactionStatusDesc": text,
            "amount": money,
            "additionalInfo": {},
        }),
        ProductArg::Va => {
            // The number is partnerServiceId, 8 characters, then customerNo.
            let number: Vec<char> = order.reference.chars().collect();
            let at = number.len().min(8);
            json!({
                "partnerServiceId": number[..at].iter().collect::<String>(),
                "customerNo": number[at..].iter().collect::<String>(),
                "virtualAccountNo": order.reference,
                "trxId": order.partner,
                "paymentRequestId": format!("latih-{}", order.partner),
                "paidAmount": money,
                "trxDateTime": timestamp(now()),
            })
        }
        ProductArg::Transfer => json!({
            "originalReferenceNo": order.reference,
            "originalPartnerReferenceNo": order.partner,
            "responseCode": "2000000",
            "responseMessage": "Request has been processed successfully",
            "amount": money,
            "additionalInfo": {
                "latestTransactionStatus": status,
                "transactionStatusDesc": text,
            },
        }),
    }
}

impl Sender {
    pub fn new(
        project: &Project,
        product: ProductArg,
        app: &str,
        client: Client,
    ) -> Result<Sender, String> {
        let app = app.trim_end_matches('/');
        let address = |path: &str| {
            let other = project.settings.callback_urls.get(path);
            other.cloned().unwrap_or_else(|| format!("{app}{path}"))
        };
        Ok(Sender {
            client,
            product,
            client_id: project.secret(project::CLIENT_ID)?,
            secret: project.secret(project::CLIENT_SECRET)?,
            provider_key: project.secret(project::PROVIDER_PRIVATE)?,
            other_key: project.secret(project::OTHER_PRIVATE)?,
            signing: project.settings.signing,
            url: address(snap_path(product)),
            token_url: address(TOKEN_PATH),
            token: None,
            sent: 0,
        })
    }

    pub fn hmac(&self) -> bool {
        self.signing == Signing::Hmac
    }

    /// The token the app gives the provider, asked for once (A20).
    async fn app_token(&mut self) -> Result<String, String> {
        if let Some(token) = &self.token {
            return Ok(token.clone());
        }
        let time = timestamp(now());
        let signed = format!("{}|{time}", self.client_id);
        let signature = sign_rsa(&self.provider_key, &signed).map_err(|e| e.to_string())?;
        let headers = [
            ("Content-Type", "application/json".to_string()),
            ("X-TIMESTAMP", time),
            ("X-CLIENT-KEY", self.client_id.clone()),
            ("X-SIGNATURE", signature),
        ]
        .map(|(name, value)| (name.to_string(), value));
        let body = br#"{"grantType":"client_credentials"}"#.to_vec();
        let answer = self
            .client
            .send("POST", &self.token_url, &headers, body, ANSWER_TIME)
            .await
            .map_err(|e| format!("no access token from the app: {e}"))?;
        let body: Value = serde_json::from_slice(&answer.body).unwrap_or_default();
        let token = body["accessToken"]
            .as_str()
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
            .filter(|_| answer.status == 200)
            .ok_or("no access token from the app")?;
        self.token = Some(token.to_string());
        Ok(token.to_string())
    }

    pub async fn message(&mut self, order: &Order, change: Change) -> Result<Message, String> {
        let status = match change {
            Change::Status(status) => status,
            _ => "00",
        };
        let mut amount = order.amount.clone();
        if change == Change::Amount {
            amount = other_amount(&amount)?;
        }
        let signed_body = body(self.product, order, &amount, status)
            .to_string()
            .into_bytes();
        let sent_body = match change {
            Change::Body => {
                let amount = other_amount(&amount)?;
                body(self.product, order, &amount, status)
                    .to_string()
                    .into_bytes()
            }
            _ => signed_body.clone(),
        };
        let token = match (self.signing, change) {
            (Signing::Rsa, _) => None,
            (Signing::Hmac, Change::UnknownToken) => Some(format!("latih-never-issued-{}", now())),
            (Signing::Hmac, _) => Some(self.app_token().await?),
        };
        let mut path = path_of(&self.url).to_string();
        if change == Change::Path {
            path.push_str("/other");
        }
        let request = Request {
            method: "POST",
            path: &path,
            body: &signed_body,
        };
        let time = timestamp(now());
        let signature = match &token {
            Some(access_token) => {
                let signed = Signed::Symmetric {
                    request,
                    access_token,
                };
                let string = signed.string_to_sign(&time).map_err(|_| "cannot sign")?;
                let other = format!("not-{}", self.secret);
                let key = match change {
                    Change::OtherKey => &other,
                    _ => &self.secret,
                };
                sign_hmac(key, &string).map_err(|e| e.to_string())?
            }
            None => {
                let signed = Signed::Asymmetric { request };
                let string = signed.string_to_sign(&time).map_err(|_| "cannot sign")?;
                let key = match change {
                    Change::OtherKey => &self.other_key,
                    _ => &self.provider_key,
                };
                sign_rsa(key, &string).map_err(|e| e.to_string())?
            }
        };
        self.sent += 1;
        let mut headers = vec![
            ("Content-Type", "application/json".to_string()),
            ("X-TIMESTAMP", time),
            ("X-PARTNER-ID", self.client_id.clone()),
            ("X-EXTERNAL-ID", format!("{}{:03}", now(), self.sent % 1000)),
            ("CHANNEL-ID", "95221".to_string()),
        ];
        match change {
            Change::NoSignature => {}
            Change::EmptySignature => headers.push(("X-SIGNATURE", String::new())),
            _ => headers.push(("X-SIGNATURE", signature)),
        }
        if let Some(token) = token {
            headers.push(("Authorization", format!("Bearer {token}")));
        }
        Ok(Message {
            headers: headers
                .into_iter()
                .map(|(name, value)| (name.to_string(), value))
                .collect(),
            body: sent_body,
        })
    }

    /// The call holds its own copies, so several can run at once.
    pub fn send(
        &self,
        message: &Message,
    ) -> impl Future<Output = Result<Answer, SendError>> + Send + 'static {
        let (client, url) = (self.client.clone(), self.url.clone());
        let (headers, body) = (message.headers.clone(), message.body.clone());
        async move { client.send("POST", &url, &headers, body, ANSWER_TIME).await }
    }
}
