//! Calls to the app: one queue for every product, with faults, retries and the
//! access token the HMAC mode needs.

use crate::config::url_path;
use crate::core::{push_bounded, Core};
use crate::view::{CallbackEntry, CallbackOutcome};
use crate::{time, CommandError, Headers, Millis, Product, Signing};
use latih_core::{sign_hmac, sign_rsa, Request, Signed};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::fmt;

const TOKEN_PATH: &str = "/v1.0/access-token/b2b";
const CHANNEL_ID: &str = "95221";
/// How long the app has to answer.
const TIMEOUT_MS: u64 = 5_000;
/// A delivery with no answer after this long counts as failed.
const LEASE_MS: u64 = 60_000;
const LATE_MS: u64 = 60_000;
const CONCURRENT: usize = 5;

/// A callback that goes wrong on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// Signed with a key the app does not trust.
    BadSignature,
    MissingSignature,
    EmptySignature,
    /// The amount is changed after signing.
    TamperedBody,
    /// Validly signed for another path.
    WrongPath,
    /// Validly signed with another amount.
    WrongAmount,
    /// Validly signed with status `06`.
    NotPaid,
    DuplicateSameId,
    DuplicateNewId,
    /// Five identical calls at once.
    Concurrent,
    /// The notice, then an older `03` notice.
    Reordered,
    Dropped,
    /// Sent a minute later.
    Late,
    /// HMAC only: a token the app never issued.
    ForgedToken,
}

impl Fault {
    /// A forgery is expected to be refused, so it is not sent again.
    fn retries(self) -> bool {
        matches!(
            self,
            Fault::DuplicateSameId | Fault::DuplicateNewId | Fault::Concurrent | Fault::Late
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeliveryId(pub u64);

/// What came back from a delivery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeliveryResult {
    Answer { status: u16, body: Vec<u8> },
    Timeout,
    Failed(String),
}

/// A request to send to the app. `Debug` hides `Authorization` and the body.
#[derive(Clone, PartialEq, Eq)]
pub struct Delivery {
    pub id: DeliveryId,
    pub method: String,
    pub url: String,
    pub headers: Headers,
    pub body: Vec<u8>,
    /// How long to wait for the answer.
    pub timeout_ms: u64,
}

/// One shell word, with nothing expanded.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\0', "").replace('\'', r"'\''"))
}

impl Delivery {
    /// A `curl` command for a POSIX shell that sends this request. It holds the
    /// headers as they are, so treat it like the request itself.
    pub fn curl(&self) -> String {
        let mut command = format!(
            "curl --globoff --max-time {} -X {} {}",
            self.timeout_ms.div_ceil(1000),
            quote(&self.method),
            quote(&self.url)
        );
        for (name, value) in &self.headers.0 {
            // `name;` is how curl sends a header with no value.
            let header = if value.is_empty() {
                format!("{name};")
            } else {
                format!("{name}: {value}")
            };
            command.push_str(" -H ");
            command.push_str(&quote(&header));
        }
        command.push_str(" --data-raw ");
        command.push_str(&quote(&String::from_utf8_lossy(&self.body)));
        command
    }
}

impl fmt::Debug for Delivery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Delivery")
            .field("id", &self.id)
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &self.headers)
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

/// Which answers from the app count as success.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Accept {
    /// These response codes, each with the HTTP status of its first 3 digits.
    Codes(Vec<String>),
    /// Any HTTP 200, for the transfer notice.
    #[allow(dead_code)] // for the transfer module
    AnyOk,
}

/// What a product wants to tell the app.
pub(crate) struct Notice {
    pub product: Product,
    /// Given back to the product with the app's answer.
    pub reference: String,
    /// The SNAP path.
    pub path: &'static str,
    /// An address the app gave for this payment. It wins over the config.
    pub url: Option<String>,
    pub body: Value,
    /// JSON pointer to the amount's `value`, for the amount faults.
    pub amount_at: Option<&'static str>,
    /// JSON pointer to the status, for `NotPaid` and `Reordered`.
    pub status_at: Option<&'static str>,
    pub accept: Accept,
    pub retry: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Job {
    product: Product,
    reference: String,
    path: String,
    url: String,
    /// The bytes sent.
    body: Vec<u8>,
    /// The bytes signed, when they differ.
    signed_body: Option<Vec<u8>>,
    external_id: String,
    fault: Option<Fault>,
    accept: Accept,
    retry: bool,
    attempt: u32,
    /// Simulated time.
    due: Millis,
}

#[derive(Clone, Serialize, Deserialize)]
struct Flight {
    id: DeliveryId,
    /// Simulated time.
    lease: Millis,
    /// `None` for the access token request.
    job: Option<Job>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Queue {
    waiting: VecDeque<Job>,
    flights: Vec<Flight>,
    /// The app's token and when it expires.
    token: Option<(String, Millis)>,
}

impl Queue {
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn app_token(&self) -> Option<&str> {
        self.token.as_ref().map(|(token, _)| token.as_str())
    }

    fn fetching_token(&self) -> bool {
        self.flights.iter().any(|f| f.job.is_none())
    }
}

/// The notice a product's answer goes back to.
#[allow(dead_code)] // read by the products that act on an answer
pub(crate) struct Sent {
    pub product: Product,
    pub reference: String,
    pub path: String,
    pub succeeded: bool,
}

/// Adds one rupiah to the amount.
fn change_amount(body: &mut Value, at: Option<&str>) -> Result<(), CommandError> {
    let value = at.and_then(|at| body.pointer_mut(at));
    let amount = value
        .as_deref()
        .and_then(Value::as_str)
        .and_then(crate::Money::parse);
    match (value, amount) {
        (Some(value), Some(amount)) => {
            *value = crate::Money(amount.0.saturating_add(100)).value().into();
            Ok(())
        }
        _ => Err(CommandError::NotAllowed(
            "this callback has no amount to change".into(),
        )),
    }
}

fn change_status(body: &mut Value, at: Option<&str>, status: &str) -> Result<(), CommandError> {
    let Some(value) = at.and_then(|at| body.pointer_mut(at)) else {
        return Err(CommandError::NotAllowed(
            "this callback has no status to change".into(),
        ));
    };
    *value = status.into();
    let text = at
        .and_then(|at| at.rsplit_once('/'))
        .map(|(parent, _)| format!("{parent}/transactionStatusDesc"));
    if let Some(text) = text.and_then(|at| body.pointer_mut(&at)) {
        *text = crate::products::status_text(status).into();
    }
    Ok(())
}

fn bytes(body: &Value) -> Vec<u8> {
    body.to_string().into_bytes()
}

impl Core {
    /// Queues a notice to the app, changed by `fault`.
    pub(crate) fn notify(
        &mut self,
        mut notice: Notice,
        fault: Option<Fault>,
    ) -> Result<(), CommandError> {
        if fault == Some(Fault::ForgedToken) && self.config.callback_signing != Signing::Hmac {
            return Err(CommandError::NotAllowed(
                "a forged token needs HMAC callback signing".into(),
            ));
        }
        let mut signed_body = None;
        let mut older = None;
        match fault {
            Some(Fault::WrongAmount) => change_amount(&mut notice.body, notice.amount_at)?,
            Some(Fault::NotPaid) => change_status(&mut notice.body, notice.status_at, "06")?,
            Some(Fault::TamperedBody) => {
                signed_body = Some(bytes(&notice.body));
                change_amount(&mut notice.body, notice.amount_at)?;
            }
            Some(Fault::Reordered) => {
                let mut body = notice.body.clone();
                change_status(&mut body, notice.status_at, "03")?;
                older = Some(body);
            }
            _ => {}
        }
        let config = &self.config;
        let url = notice
            .url
            .take()
            .or_else(|| config.callback_overrides.get(notice.path).cloned())
            .or_else(|| {
                let base = config.callback_base_url.as_ref()?;
                Some(format!("{}{}", base.trim_end_matches('/'), notice.path))
            });
        let now = self.now();
        let job = Job {
            product: notice.product,
            reference: notice.reference,
            path: notice.path.into(),
            url: url.clone().unwrap_or_default(),
            body: bytes(&notice.body),
            signed_body,
            external_id: self.external_id(),
            fault,
            accept: notice.accept,
            retry: notice.retry && fault.is_none_or(Fault::retries),
            attempt: 1,
            due: now,
        };
        if fault == Some(Fault::Dropped) {
            self.log_job(&job, CallbackOutcome::Dropped, "dropped on purpose");
            return Ok(());
        }
        if url.as_deref().and_then(url_path).is_none() {
            self.log_job(&job, CallbackOutcome::NotSent, "no usable callback address");
            return Ok(());
        }
        let jobs = match fault {
            Some(Fault::DuplicateSameId) => vec![job.clone(), job],
            Some(Fault::DuplicateNewId) => {
                let external_id = self.external_id();
                vec![job.clone(), Job { external_id, ..job }]
            }
            Some(Fault::Concurrent) => vec![job; CONCURRENT],
            Some(Fault::Reordered) => {
                let second = Job {
                    body: older.as_ref().map(bytes).unwrap_or_default(),
                    external_id: self.external_id(),
                    due: now.saturating_add(1_000),
                    ..job.clone()
                };
                vec![job, second]
            }
            Some(Fault::Late) => vec![Job {
                due: now.saturating_add(LATE_MS),
                ..job
            }],
            _ => vec![job],
        };
        for job in jobs {
            self.enqueue(job);
        }
        Ok(())
    }

    fn enqueue(&mut self, job: Job) {
        let max = self.config.limits.max_queue;
        push_bounded(&mut self.queue.waiting, job, max);
    }

    fn entry(&self, id: DeliveryId, job: &Job, outcome: CallbackOutcome) -> CallbackEntry {
        CallbackEntry {
            id,
            product: Some(job.product),
            reference_no: job.reference.clone(),
            url: self.log_text(job.url.as_bytes()),
            headers: Vec::new(),
            body: self.log_text(&job.body),
            fault: job.fault,
            attempt: job.attempt,
            at: time::format(self.now()),
            outcome,
            status: None,
            answer: String::new(),
            next_retry_at: None,
        }
    }

    fn log_entry(&mut self, entry: CallbackEntry) {
        let max = self.config.limits.max_log;
        push_bounded(&mut self.callbacks, entry, max);
    }

    fn log_job(&mut self, job: &Job, outcome: CallbackOutcome, why: &str) {
        let id = DeliveryId(self.next_number());
        let mut entry = self.entry(id, job, outcome);
        entry.answer = why.into();
        self.log_entry(entry);
    }

    /// Signs a job as it is sent, so that every attempt has a new timestamp.
    fn build(&mut self, id: DeliveryId, job: &Job) -> Delivery {
        let timestamp = time::format(self.now());
        let path = url_path(&job.url).unwrap_or("/");
        let signed_path = match job.fault {
            Some(Fault::WrongPath) => format!("{path}/other"),
            _ => path.to_string(),
        };
        let request = Request {
            method: "POST",
            path: &signed_path,
            body: job.signed_body.as_deref().unwrap_or(&job.body),
        };
        let token = match (self.config.callback_signing, job.fault) {
            (Signing::Rsa, _) => None,
            (Signing::Hmac, Some(Fault::ForgedToken)) => Some(self.unissued_token()),
            (Signing::Hmac, _) => Some(self.queue.app_token().unwrap_or_default().to_string()),
        };
        let config = &self.config;
        let bad = job.fault == Some(Fault::BadSignature);
        let signature = match &token {
            Some(access_token) => Signed::Symmetric {
                request,
                access_token,
            }
            .string_to_sign(&timestamp)
            .ok()
            .and_then(|s| {
                let secret = &config.client_secret;
                let other = format!("not-{secret}");
                sign_hmac(if bad { &other } else { secret }, &s).ok()
            }),
            None => Signed::Asymmetric { request }
                .string_to_sign(&timestamp)
                .ok()
                .and_then(|s| {
                    let key = if bad {
                        &config.other_private_key
                    } else {
                        &config.provider_private_key
                    };
                    sign_rsa(key, &s).ok()
                }),
        };
        let mut headers = Headers::default();
        headers.push("Content-Type", "application/json");
        headers.push("X-TIMESTAMP", timestamp);
        match job.fault {
            Some(Fault::MissingSignature) => {}
            Some(Fault::EmptySignature) => headers.push("X-SIGNATURE", ""),
            // Signing fails only with a damaged saved state.
            _ => headers.push("X-SIGNATURE", signature.unwrap_or_default()),
        }
        headers.push("X-PARTNER-ID", config.client_id.clone());
        headers.push("X-EXTERNAL-ID", job.external_id.clone());
        headers.push("CHANNEL-ID", CHANNEL_ID);
        if let Some(token) = token {
            headers.push("Authorization", format!("Bearer {token}"));
        }
        Delivery {
            id,
            method: "POST".into(),
            url: job.url.clone(),
            headers,
            body: job.body.clone(),
            timeout_ms: TIMEOUT_MS,
        }
    }

    fn token_url(&self) -> Option<String> {
        let config = &self.config;
        config
            .callback_overrides
            .get(TOKEN_PATH)
            .cloned()
            .or_else(|| {
                let base = config.callback_base_url.as_ref()?;
                Some(format!("{}{TOKEN_PATH}", base.trim_end_matches('/')))
            })
    }

    /// The call that gets a token from the app, signed with Latih's key.
    fn token_delivery(&mut self) -> Delivery {
        let id = DeliveryId(self.next_number());
        let timestamp = time::format(self.now());
        let client_id = self.config.client_id.clone();
        let string = format!("{client_id}|{timestamp}");
        let signature = sign_rsa(&self.config.provider_private_key, &string).unwrap_or_default();
        let mut headers = Headers::default();
        headers.push("Content-Type", "application/json");
        headers.push("X-TIMESTAMP", timestamp);
        headers.push("X-CLIENT-KEY", client_id);
        headers.push("X-SIGNATURE", signature);
        let lease = self.now().saturating_add(LEASE_MS);
        self.queue.flights.push(Flight {
            id,
            lease,
            job: None,
        });
        Delivery {
            id,
            method: "POST".into(),
            // With overrides only, there may be no token address. The send then
            // fails and the callbacks record it.
            url: self.token_url().unwrap_or_default(),
            headers,
            body: br#"{"grantType":"client_credentials"}"#.to_vec(),
            timeout_ms: TIMEOUT_MS,
        }
    }

    fn needs_token(&self, job: &Job) -> bool {
        self.config.callback_signing == Signing::Hmac
            && job.fault != Some(Fault::ForgedToken)
            && self
                .queue
                .token
                .as_ref()
                .is_none_or(|(_, expires)| *expires <= self.now())
    }

    /// Deliveries that had no answer within their lease.
    pub(crate) fn expired(&self) -> Vec<DeliveryId> {
        let now = self.now();
        let flights = self.queue.flights.iter();
        flights.filter(|f| f.lease <= now).map(|f| f.id).collect()
    }

    pub(crate) fn take_due(&mut self) -> Vec<Delivery> {
        let now = self.now();
        let mut out = Vec::new();
        let mut want_token = false;
        let mut later = VecDeque::new();
        for job in std::mem::take(&mut self.queue.waiting) {
            if job.due > now {
                later.push_back(job);
            } else if self.needs_token(&job) {
                want_token = true;
                later.push_back(job);
            } else {
                let id = DeliveryId(self.next_number());
                let delivery = self.build(id, &job);
                let mut entry = self.entry(id, &job, CallbackOutcome::Waiting);
                entry.headers = self.log_headers(&delivery.headers);
                self.log_entry(entry);
                self.queue.flights.push(Flight {
                    id,
                    lease: now.saturating_add(LEASE_MS),
                    job: Some(job),
                });
                out.push(delivery);
            }
        }
        self.queue.waiting = later;
        if want_token && !self.queue.fetching_token() {
            out.push(self.token_delivery());
        }
        out
    }

    pub(crate) fn delivered(&mut self, id: DeliveryId, result: &DeliveryResult) -> Option<Sent> {
        let at = self.queue.flights.iter().position(|f| f.id == id)?;
        let flight = self.queue.flights.remove(at);
        let max = self.config.limits.max_body;
        let answer: Option<(u16, Value)> = match result {
            DeliveryResult::Answer { status, body } if body.len() <= max => {
                Some((*status, serde_json::from_slice(body).unwrap_or(Value::Null)))
            }
            DeliveryResult::Answer { status, .. } => Some((*status, Value::Null)),
            _ => None,
        };
        let Some(job) = flight.job else {
            self.token_answered(id, answer);
            return None;
        };
        let code = answer
            .as_ref()
            .and_then(|(_, body)| body.get("responseCode")?.as_str());
        let succeeded = match (&job.accept, &answer) {
            (Accept::AnyOk, Some((status, _))) => *status == 200,
            (Accept::Codes(codes), Some((status, _))) => code.is_some_and(|code| {
                codes.iter().any(|c| c == code) && code.starts_with(&status.to_string())
            }),
            (_, None) => false,
        };
        if answer.as_ref().is_some_and(|(status, _)| *status == 401)
            && code.is_some_and(|c| c.ends_with("01"))
        {
            self.queue.token = None;
        }
        let text = match result {
            DeliveryResult::Answer { body, .. } => self.log_text(body),
            DeliveryResult::Timeout => "no answer in time".into(),
            DeliveryResult::Failed(why) => self.log_text(why.as_bytes()),
        };
        let retry_at = if succeeded { None } else { self.retry(&job) };
        if let Some(entry) = self.callbacks.iter_mut().find(|e| e.id == id) {
            entry.outcome = if succeeded {
                CallbackOutcome::Succeeded
            } else {
                CallbackOutcome::Failed
            };
            entry.status = answer.as_ref().map(|(status, _)| *status);
            entry.answer = text;
            entry.next_retry_at = retry_at.map(time::format);
        }
        Some(Sent {
            product: job.product,
            reference: job.reference,
            path: job.path,
            succeeded,
        })
    }

    /// Queues the next attempt, if the schedule has one, and says when.
    fn retry(&mut self, job: &Job) -> Option<Millis> {
        if !job.retry {
            return None;
        }
        let index = usize::try_from(job.attempt).ok()?.checked_sub(1)?;
        let wait = *self.config.limits.retry_seconds.get(index)?;
        let due = self.now().saturating_add(wait.saturating_mul(1000));
        self.enqueue(Job {
            attempt: job.attempt + 1,
            due,
            ..job.clone()
        });
        Some(due)
    }

    fn token_answered(&mut self, id: DeliveryId, answer: Option<(u16, Value)>) {
        let found = answer.as_ref().and_then(|(status, body)| {
            let token = body.get("accessToken")?.as_str()?;
            let usable = !token.is_empty()
                && token.len() <= 2048
                && token.bytes().all(|b| b.is_ascii_graphic());
            let seconds = match body.get("expiresIn") {
                Some(Value::String(s)) => s.parse().ok(),
                value => value.and_then(Value::as_u64),
            };
            ((200..300).contains(status) && usable)
                .then(|| (token.to_string(), seconds.unwrap_or(900)))
        });
        let url = self.token_url().unwrap_or_default();
        let entry = CallbackEntry {
            id,
            product: None,
            reference_no: String::new(),
            url: self.log_text(url.as_bytes()),
            headers: Vec::new(),
            body: String::new(),
            fault: None,
            attempt: 1,
            at: time::format(self.now()),
            outcome: if found.is_some() {
                CallbackOutcome::Succeeded
            } else {
                CallbackOutcome::Failed
            },
            status: answer.map(|(status, _)| status),
            // The answer holds the token, so it is not kept.
            answer: "access token request".into(),
            next_retry_at: None,
        };
        self.log_entry(entry);
        let now = self.now();
        match found {
            Some((token, seconds)) => {
                // At least a minute, so that waiting callbacks can use it.
                let life = seconds.clamp(60, 86_400) * 1000;
                self.queue.token = Some((token, now.saturating_add(life)));
            }
            None => {
                self.queue.token = None;
                let (failed, rest): (VecDeque<Job>, VecDeque<Job>) =
                    std::mem::take(&mut self.queue.waiting)
                        .into_iter()
                        .partition(|job| job.due <= now && self.needs_token(job));
                self.queue.waiting = rest;
                for job in failed {
                    let retry_at = self.retry(&job);
                    self.log_job(
                        &job,
                        CallbackOutcome::Failed,
                        "no access token from the app",
                    );
                    if let Some(entry) = self.callbacks.back_mut() {
                        entry.next_retry_at = retry_at.map(time::format);
                    }
                }
            }
        }
    }

    pub(crate) fn next_due(&self) -> Option<Millis> {
        let fetching = self.queue.fetching_token();
        self.queue
            .waiting
            .iter()
            .filter(|job| !(fetching && self.needs_token(job)))
            .map(|job| job.due)
            .chain(self.queue.flights.iter().map(|f| f.lease))
            .min()
            .map(|due| due.saturating_sub(self.offset))
    }
}
