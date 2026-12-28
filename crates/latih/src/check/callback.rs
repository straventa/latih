//! Builds and signs the callbacks `check` sends, right or wrong on purpose.

use super::judge::Order;
use super::ProductArg;
use crate::client::{Answer, Client, SendError};
use crate::project::{self, Project};
use crate::server::now;
use latih_core::{sign_hmac, sign_rsa, Request, Signed};
use latih_sandbox::provider::{self, Profile};
use latih_sandbox::{notice, timestamp, url_path, Money, Signing};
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
    /// Signed correctly, with bytes that change when the JSON is written again.
    Raw,
}

/// A JSON string whose bytes no usual JSON writer keeps: an escaped and a plain
/// slash, and a raw and an escaped accented letter. JavaScript and PHP rewrite
/// these in opposite directions.
const RAW: &str = r#""a\/b/c é \u00e9""#;
/// Stands in the JSON value where `RAW` goes in the bytes.
const RAW_MARK: &str = "latih-raw-bytes";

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
    profile: Option<&'static Profile>,
    url: String,
    token_url: String,
    token: Option<String>,
    sent: u64,
}

/// The callback `up` would send for this order.
fn body(product: ProductArg, order: &Order, status: &str) -> Result<Value, String> {
    let amount = Money::parse(&order.amount)
        .ok_or("the create route gave an amount that is not like 10000.00")?;
    let paid = notice::Paid {
        reference_no: &order.reference,
        partner_reference_no: &order.partner,
        amount,
    };
    let time = timestamp(now());
    Ok(match product {
        ProductArg::Qris => notice::qris(&paid, status, None),
        ProductArg::Ewallet => {
            let external = now().to_string();
            notice::debit(&paid, status, &external, &time, Some(&time), None)
        }
        ProductArg::Transfer => {
            let (source, beneficiary) = &order.accounts;
            notice::transfer(&paid, status, source, beneficiary, None)
        }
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
                "paidAmount": { "value": order.amount, "currency": "IDR" },
                "trxDateTime": time,
            })
        }
    })
}

impl Sender {
    pub fn new(
        project: &Project,
        product: ProductArg,
        app: &str,
        client: Client,
    ) -> Result<Sender, String> {
        let app = app.trim_end_matches('/');
        let urls = &project.settings.callback_urls;
        let address = |path: &str| {
            let other = urls.get(path);
            other.cloned().unwrap_or_else(|| format!("{app}{path}"))
        };
        let name = project.provider.as_deref();
        let profile = name.and_then(|n| provider::find(n, product.product()));
        // An address named for the SNAP path holds for the provider's too.
        let usual = notice::path(product.product());
        let path = profile.map_or(usual, |p| p.path);
        let url = urls.get(path).or_else(|| urls.get(usual));
        let url = url.cloned().unwrap_or_else(|| format!("{app}{path}"));
        Ok(Sender {
            client,
            product,
            client_id: project.secret(project::CLIENT_ID)?,
            secret: project.secret(project::CLIENT_SECRET)?,
            provider_key: project.secret(project::PROVIDER_PRIVATE)?,
            other_key: project.secret(project::OTHER_PRIVATE)?,
            signing: project.signing(),
            profile,
            url,
            token_url: address(TOKEN_PATH),
            token: None,
            sent: 0,
        })
    }

    pub fn hmac(&self) -> bool {
        self.signing == Signing::Hmac
    }

    /// Whether a change to the body or the path breaks the signature.
    pub fn covers_body(&self) -> bool {
        self.hmac() || self.profile.is_none_or(|p| p.signs_body)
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
        let product = self.product.product();
        let failed = |why: latih_sandbox::CommandError| why.to_string();
        let mut content = body(self.product, order, status)?;
        if change == Change::Amount {
            notice::change_amount(product, &mut content).map_err(failed)?;
        }
        let shaped_at = now();
        let shaped = |mut body: Value| {
            if let Some(profile) = self.profile {
                profile.shape(&mut body, shaped_at);
            }
            if change != Change::Raw {
                return body.to_string().into_bytes();
            }
            body["additionalInfo"]["latihRawBody"] = RAW_MARK.into();
            let mark = format!("\"{RAW_MARK}\"");
            body.to_string().replace(&mark, RAW).into_bytes()
        };
        let signed_body = shaped(content.clone());
        if change == Change::Body {
            notice::change_amount(product, &mut content).map_err(failed)?;
        }
        let sent_body = shaped(content);
        let token = match (self.signing, change) {
            (Signing::Rsa, _) => None,
            (Signing::Hmac, Change::UnknownToken) => Some(format!("latih-never-issued-{}", now())),
            (Signing::Hmac, _) => Some(self.app_token().await?),
        };
        let mut path = url_path(&self.url).unwrap_or("/").to_string();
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
                let own = self.profile;
                let string = match own.and_then(|p| p.string_to_sign(&self.client_id, &time)) {
                    Some(string) => string,
                    None => signed.string_to_sign(&time).map_err(|_| "cannot sign")?,
                };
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
        let mut headers: Vec<_> = headers
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect();
        if let Some(profile) = self.profile {
            profile.headers(&mut headers, &self.client_id);
        }
        Ok(Message {
            headers,
            body: sent_body,
        })
    }

    /// Where callbacks go, without what may hold a secret: user info and query.
    pub fn shown_url(&self) -> String {
        shown(&self.url)
    }

    /// A callback in the form `latih explain --request` reads.
    pub fn as_request(&self, message: &Message) -> Vec<u8> {
        let path = url_path(&self.url).unwrap_or("/");
        let mut text = format!("POST {path} HTTP/1.1\n");
        for (name, value) in &message.headers {
            text.push_str(&format!("{name}: {value}\n"));
        }
        text.push('\n');
        let mut bytes = text.into_bytes();
        bytes.extend_from_slice(&message.body);
        bytes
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

fn shown(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority.rsplit('@').next().unwrap_or_default();
    let rest = format!("{host}{path}");
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    format!("{scheme}://{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shown_address_holds_no_user_info_or_query() {
        for url in [
            "http://user:pass@127.0.0.1:3000/a?key=secret",
            "http://user:pa?ss@127.0.0.1:3000/a#secret",
        ] {
            assert_eq!(shown(url), "http://127.0.0.1:3000/a");
        }
    }
}
