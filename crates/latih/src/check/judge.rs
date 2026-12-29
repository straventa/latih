//! The test routes of the app, and how its answers are judged. Nothing the app
//! sends is repeated in a report, except a 7 digit response code.

use super::report::{Row, Status};
use super::{ProductArg, Scenario};
use crate::client::{Answer, Client, SendError, TIMEOUT};
use serde::Deserialize;
use serde_json::{json, Value};

/// What the create route answers.
#[derive(Deserialize)]
pub struct Order {
    #[serde(rename = "partnerReferenceNo")]
    pub partner: String,
    #[serde(rename = "referenceNo")]
    pub reference: String,
    pub amount: String,
    /// The source and beneficiary accounts of a transfer, as the provider holds
    /// them, or those of the demo app for an order made elsewhere.
    #[serde(skip)]
    pub accounts: (String, String),
}

async fn post(client: &Client, url: &str, name: &str, body: &Value) -> Result<Vec<u8>, String> {
    let headers = [("Content-Type".to_string(), "application/json".to_string())];
    let answer = client
        .send(
            "POST",
            url,
            &headers,
            body.to_string().into_bytes(),
            TIMEOUT,
        )
        .await
        .map_err(|e| format!("the {name} route failed: {e}"))?;
    if !(200..300).contains(&answer.status) {
        return Err(format!("the {name} route answered HTTP {}", answer.status));
    }
    Ok(answer.body)
}

pub async fn create(client: &Client, url: &str, product: ProductArg) -> Result<Order, String> {
    let body = post(client, url, "create", &json!({ "product": product.name() })).await?;
    serde_json::from_slice(&body).map_err(|_| {
        "the create route did not answer partnerReferenceNo, referenceNo and amount".into()
    })
}

fn about(product: ProductArg, order: &Order) -> Value {
    json!({
        "product": product.name(),
        "partnerReferenceNo": order.partner,
        "referenceNo": order.reference,
    })
}

pub async fn call_route(
    client: &Client,
    url: &str,
    product: ProductArg,
    order: &Order,
) -> Result<(), String> {
    post(client, url, "reconcile", &about(product, order))
        .await
        .map(drop)
}

pub async fn credits(
    client: &Client,
    url: &str,
    product: ProductArg,
    order: &Order,
) -> Result<u64, String> {
    let body = post(client, url, "probe", &about(product, order)).await?;
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    body["credits"]
        .as_u64()
        .ok_or("the probe route did not answer {\"credits\": n}".into())
}

/// What the answer to one callback must be.
#[derive(Clone, Copy)]
pub enum Expect {
    /// The success code. A repeat may also say "inconsistent request" where
    /// that counts as success.
    Success {
        repeat: bool,
    },
    /// Any 2xx.
    Accepted,
    /// A 4xx; 401 with this case code is the right one.
    Rejected {
        case: u8,
    },
    ClientError,
    /// Any answer that is not a crash.
    Answered,
}

/// The SNAP service code, or `None` where there are no response codes.
fn service(product: ProductArg) -> Option<&'static str> {
    match product {
        ProductArg::Qris => Some("52"),
        ProductArg::Va => Some("25"),
        ProductArg::Ewallet => Some("56"),
        ProductArg::Transfer => None,
    }
}

pub struct Verdicts {
    product: ProductArg,
    /// What the app answered, without repeats.
    codes: Vec<String>,
    /// The HTTP status of the last answer.
    status: Option<u16>,
    /// The 7 digit response code of the last answer.
    code: Option<String>,
    failure: Option<String>,
    warning: Option<String>,
}

impl Verdicts {
    pub fn new(product: ProductArg) -> Verdicts {
        Verdicts {
            product,
            codes: Vec::new(),
            status: None,
            code: None,
            failure: None,
            warning: None,
        }
    }

    pub fn add(&mut self, expect: Expect, answer: Result<Answer, SendError>) {
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                self.failure.get_or_insert(error.to_string());
                return;
            }
        };
        let body: Value = serde_json::from_slice(&answer.body).unwrap_or_default();
        let code = body["responseCode"]
            .as_str()
            .filter(|c| c.len() == 7 && c.bytes().all(|b| b.is_ascii_digit()));
        let status = answer.status;
        self.status = Some(status);
        self.code = code.map(str::to_string);
        let got = code.map_or(format!("HTTP {status}"), str::to_string);
        if !self.codes.contains(&got) {
            self.codes.push(got.clone());
        }
        if status >= 500 {
            self.failure
                .get_or_insert(format!("the app crashed: {got}"));
            return;
        }
        let service = service(self.product);
        let client_error = (400..500).contains(&status);
        match expect {
            Expect::Success { repeat } => {
                let ok = match service {
                    None => status == 200,
                    Some(service) => {
                        let success = format!("200{service}00");
                        let inconsistent = repeat && self.product == ProductArg::Va;
                        (status == 200 && code == Some(&success))
                            || (inconsistent && status == 404 && code == Some("4042518"))
                    }
                };
                // A virtual account payment can be refused inside a success.
                let flag = body["virtualAccountData"]["paymentFlagStatus"].as_str();
                if !ok || matches!(flag, Some("01" | "02")) {
                    let wanted = service.map_or("HTTP 200".into(), |s| format!("200{s}00"));
                    self.failure
                        .get_or_insert(format!("expected {wanted}, got {got}"));
                }
            }
            Expect::Accepted => {
                if !(200..300).contains(&status) {
                    self.failure
                        .get_or_insert(format!("expected 2xx, got {got}"));
                }
            }
            Expect::Rejected { .. } | Expect::ClientError if !client_error || status == 404 => {
                self.failure
                    .get_or_insert(format!("expected a refusal, got {got}"));
            }
            Expect::Rejected { case } => {
                if let Some(wanted) = service.map(|s| format!("401{s}{case:02}")) {
                    if code != Some(wanted.as_str()) {
                        self.warning
                            .get_or_insert(format!("expected {wanted}, got {got}"));
                    }
                }
            }
            Expect::ClientError | Expect::Answered => {}
        }
    }

    pub fn status(&self) -> Option<u16> {
        self.status
    }

    /// The case of the last response code, if it is one of this service for
    /// that answer's HTTP status. Two digits, so a report may use it.
    pub fn case(&self) -> Option<&str> {
        let (status, code) = (self.status?.to_string(), self.code.as_deref()?);
        let ours = service(self.product).is_none_or(|s| &code[3..5] == s);
        (ours && code.starts_with(&status)).then(|| &code[5..])
    }

    /// Whether an answer was wrong, whatever the credits.
    pub fn refused(&self) -> bool {
        self.failure.is_some()
    }

    pub fn finish(self, scenario: Scenario, expected: u64, credits: Result<u64, String>) -> Row {
        let plural = |n: u64| if n == 1 { "credit" } else { "credits" };
        let wrong_credits = match &credits {
            Ok(n) if *n != expected => {
                Some(format!("expected {expected} {}, got {n}", plural(expected)))
            }
            _ => None,
        };
        if let Some(why) = self.failure.clone().or(wrong_credits) {
            return Row::new(scenario, Status::Fail, &why);
        }
        let mut detail = self.codes.join(" and ");
        match credits {
            Ok(n) => {
                if !detail.is_empty() {
                    detail.push_str(", ");
                }
                detail.push_str(&format!("{n} {}", plural(n)));
            }
            Err(why) => return Row::new(scenario, Status::NotChecked, &why),
        }
        match self.warning {
            Some(warning) => Row::new(scenario, Status::Warn, &format!("{warning}; {detail}")),
            None => Row::new(scenario, Status::Pass, &detail),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_code_of_this_service_and_status_has_a_case() {
        for (status, code, case) in [
            (404, "4045213", Some("13")),
            (401, "4015201", Some("01")),
            (404, "4040000", None),
            (404, "2005200", None),
            (404, "404", None),
        ] {
            let mut seen = Verdicts::new(ProductArg::Qris);
            let body = json!({ "responseCode": code }).to_string().into_bytes();
            seen.add(Expect::Answered, Ok(Answer { status, body }));
            assert_eq!(seen.case(), case, "{status} {code}");
        }
    }

    fn verdict(product: ProductArg, answers: &[(Expect, u16, Value)], credits: u64) -> Row {
        let mut seen = Verdicts::new(product);
        for (expect, status, body) in answers {
            let (status, body) = (*status, body.to_string().into_bytes());
            seen.add(*expect, Ok(Answer { status, body }));
        }
        seen.finish(Scenario::Paid, 1, Ok(credits))
    }

    #[test]
    fn a_verdict_follows_the_answers_and_the_credits() {
        use Status::{Fail, Pass, Warn};
        let success = Expect::Success { repeat: false };
        let repeat = Expect::Success { repeat: true };
        let refused = Expect::Rejected { case: 0 };
        let code = |c: &str| json!({ "responseCode": c });
        let inconsistent = |expect| (expect, 404, code("4042518"));
        for (product, answer, expected) in [
            (ProductArg::Qris, (success, 200, code("2005200")), Pass),
            (ProductArg::Qris, (success, 200, code("2005600")), Fail),
            (ProductArg::Qris, (success, 201, code("2005200")), Fail),
            // Inconsistent request is a success for a repeated VA payment only.
            (ProductArg::Va, inconsistent(repeat), Pass),
            (ProductArg::Va, inconsistent(success), Fail),
            (ProductArg::Qris, inconsistent(repeat), Fail),
            (ProductArg::Va, (repeat, 200, code("4042518")), Fail),
            (ProductArg::Va, (repeat, 404, code("4042500")), Fail),
            (ProductArg::Transfer, (success, 200, json!({})), Pass),
            (ProductArg::Qris, (refused, 401, code("4015200")), Pass),
            (ProductArg::Qris, (refused, 400, code("4005200")), Warn),
            (ProductArg::Qris, (refused, 404, code("4045200")), Fail),
            (ProductArg::Qris, (Expect::Accepted, 204, json!({})), Pass),
            (ProductArg::Qris, (Expect::Answered, 500, json!({})), Fail),
        ] {
            let row = verdict(product, std::slice::from_ref(&answer), 1);
            assert_eq!(row.status, expected, "{} {}", answer.1, answer.2);
        }
        let same = (success, 200, code("2005200"));
        let twice = [same.clone(), same.clone()];
        let row = verdict(ProductArg::Qris, &twice, 1);
        let shown = format!("{:?}", row.status);
        assert_eq!(shown, "Pass");
        for credits in [0, 2] {
            assert_eq!(verdict(ProductArg::Qris, &twice, credits).status, Fail);
        }
    }
}
