//! Calls to the app: one queue for every product, with faults, retries and the
//! access token the HMAC mode needs.

use crate::config::url_path;
use crate::core::{push_bounded, Core};
use crate::notice::{change_amount, change_status};
use crate::provider::Profile;
use crate::view::{CallbackEntry, CallbackOutcome};
use crate::{time, CommandError, Headers, Millis, Product, Signing};
use latih_core::{sign_hmac, sign_rsa, Request, Signed};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::fmt;

const TOKEN_PATH: &str = "/v1.0/access-token/b2b";
const CHANNEL_ID: &str = "95221";
/// Stands in for the app's address in the `curl` text when there is none. The
/// signature covers the path only, so the reader may change this part.
const NO_ADDRESS_BASE: &str = "http://localhost:3000";
/// How long the app has to answer.
const TIMEOUT_MS: u64 = 5_000;
/// A delivery with no answer after this long counts as failed. Real time: it
/// guards a real call, so moving the simulated clock does not end it.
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
    /// Whether the callback is shaped as the provider's profile says. The
    /// demo app's never are.
    #[serde(default)]
    profiled: bool,
    attempt: u32,
    /// Simulated time.
    due: Millis,
}

#[derive(Clone, Serialize, Deserialize)]
struct Flight {
    id: DeliveryId,
    /// Real time.
    lease: Millis,
    /// The app's token this call carries, so that an echo of it can be hidden.
    token: Option<String>,
    /// `None` for the access token request.
    job: Option<Job>,
    /// Whether the call is for the demo app.
    #[serde(default)]
    demo: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Queue {
    waiting: VecDeque<Job>,
    flights: Vec<Flight>,
    /// The app's token and when it expires.
    token: Option<(String, Millis)>,
    /// The demo app's own, so that neither receiver sees the other's.
    #[serde(default)]
    demo_token: Option<(String, Millis)>,
    /// Ends of attempts that the products have not been told about. It is
    /// empty between calls.
    #[serde(skip)]
    pub ended: VecDeque<Sent>,
}

impl Queue {
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    /// Both receivers' tokens, to hide them in logs.
    pub fn app_tokens(&self) -> impl Iterator<Item = &str> {
        let tokens = [&self.token, &self.demo_token].into_iter().flatten();
        tokens.map(|(token, _)| token.as_str())
    }

    fn token_of(&self, demo: bool) -> &Option<(String, Millis)> {
        if demo {
            &self.demo_token
        } else {
            &self.token
        }
    }

    fn set_token(&mut self, demo: bool, token: Option<(String, Millis)>) {
        if demo {
            self.demo_token = token;
        } else {
            self.token = token;
        }
    }

    pub fn forget_token(&mut self) {
        self.token = None;
        self.demo_token = None;
    }

    fn fetching_token(&self, demo: bool) -> bool {
        self.flights
            .iter()
            .any(|f| f.job.is_none() && f.demo == demo)
    }

    pub fn for_demo(&self, id: DeliveryId) -> bool {
        self.flights.iter().any(|f| f.id == id && f.demo)
    }
}

/// How one attempt at a notice ended, told to its product.
#[derive(Clone)]
#[allow(dead_code)] // read by the products that act on an answer
pub(crate) struct Sent {
    pub product: Product,
    pub reference: String,
    pub path: String,
    pub succeeded: bool,
    /// The HTTP status and the JSON body. The body is `Null` if it is not JSON
    /// or is over `max_body`. `None` if there was no answer.
    pub answer: Option<(u16, Value)>,
    /// When the next attempt is due, in simulated time. `None`: this was the
    /// last one.
    pub retry_at: Option<Millis>,
    pub fault: Option<Fault>,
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
        // The provider's shape is for the developer's app, and for the one
        // payment callback of a product.
        let profile = self
            .profile(notice.product)
            .filter(|_| notice.path == crate::notice::path(notice.product))
            .filter(|_| !self.names_demo_order(&bytes(&notice.body)));
        if profile.is_some_and(|p| !p.signs_body)
            && self.config.callback_signing == Signing::Rsa
            && matches!(fault, Some(Fault::TamperedBody | Fault::WrongPath))
        {
            return Err(CommandError::NotAllowed(
                "this provider's signature covers neither the body nor the path".into(),
            ));
        }
        let mut signed_body = None;
        let mut older = None;
        match fault {
            Some(Fault::WrongAmount) => change_amount(notice.product, &mut notice.body)?,
            Some(Fault::NotPaid) => change_status(notice.product, &mut notice.body, "06")?,
            Some(Fault::TamperedBody) => {
                signed_body = Some(bytes(&notice.body));
                change_amount(notice.product, &mut notice.body)?;
            }
            Some(Fault::Reordered) => {
                let mut body = notice.body.clone();
                change_status(notice.product, &mut body, "03")?;
                older = Some(body);
            }
            _ => {}
        }
        let path = profile.map_or(notice.path, |p| p.path);
        let config = &self.config;
        let url = notice
            .url
            .take()
            .or_else(|| config.callback_overrides.get(path).cloned())
            .or_else(|| config.callback_overrides.get(notice.path).cloned())
            .or_else(|| {
                let base = config.callback_base_url.as_ref()?;
                Some(format!("{}{path}", base.trim_end_matches('/')))
            });
        let now = self.now();
        if let Some(profile) = profile {
            for body in [Some(&mut notice.body), older.as_mut()]
                .into_iter()
                .flatten()
            {
                profile.shape(body, now);
            }
            if let Some(signed) = &mut signed_body {
                // The bytes before the tampering, in the same shape.
                let mut body = serde_json::from_slice(signed).unwrap_or_default();
                profile.shape(&mut body, now);
                *signed = bytes(&body);
            }
        }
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
            profiled: profile.is_some(),
            attempt: 1,
            due: now,
        };
        if fault == Some(Fault::Dropped) {
            self.abandon(&job, CallbackOutcome::Dropped, "dropped on purpose");
            return Ok(());
        }
        if url.as_deref().and_then(url_path).is_none() {
            self.no_address(&job);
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
        self.queue.waiting.push_back(job);
        while self.queue.waiting.len() > self.config.limits.max_queue {
            let Some(oldest) = self.queue.waiting.pop_front() else {
                break;
            };
            let why = "dropped: too many callbacks are waiting";
            self.abandon(&oldest, CallbackOutcome::NotSent, why);
        }
    }

    fn report(
        &mut self,
        job: &Job,
        answer: Option<(u16, Value)>,
        succeeded: bool,
        retry_at: Option<Millis>,
    ) {
        self.queue.ended.push_back(Sent {
            product: job.product,
            reference: job.reference.clone(),
            path: job.path.clone(),
            succeeded,
            answer,
            retry_at,
            fault: job.fault,
        });
    }

    /// Logs and reports a job that will never be sent.
    fn abandon(&mut self, job: &Job, outcome: CallbackOutcome, why: &str) {
        self.log_job(job, outcome, why);
        self.report(job, None, false, None);
    }

    /// Like `abandon`, and logs the `curl` text to send the callback by hand.
    fn no_address(&mut self, job: &Job) {
        let id = DeliveryId(self.next_number());
        let addressed = Job {
            url: format!(
                "{NO_ADDRESS_BASE}{}",
                self.profile_of(job).map_or(job.path.as_str(), |p| p.path)
            ),
            ..job.clone()
        };
        let delivery = self.build(id, &addressed);
        let mut entry = self.entry(id, job, CallbackOutcome::NotSent);
        entry.answer = "no usable callback address".into();
        entry.curl = self.log_curl(&delivery);
        self.log_entry(entry);
        self.report(job, None, false, None);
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
            curl: None,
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

    fn profile_of(&self, job: &Job) -> Option<&'static Profile> {
        self.profile(job.product).filter(|_| job.profiled)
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
            (Signing::Hmac, _) => {
                let token = self.queue.token_of(self.is_demo(job)).as_ref();
                Some(token.map(|(token, _)| token.clone()).unwrap_or_default())
            }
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
            None => self
                .profile_of(job)
                .and_then(|p| p.string_to_sign(&config.client_id, &timestamp))
                .or_else(|| {
                    Signed::Asymmetric { request }
                        .string_to_sign(&timestamp)
                        .ok()
                })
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
        if let Some(profile) = self.profile_of(job) {
            profile.headers(&mut headers.0, &self.config.client_id);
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
    fn token_delivery(&mut self, demo: bool) -> Delivery {
        let id = DeliveryId(self.next_number());
        // The app judges the age of this by the real clock, which it shares.
        let timestamp = time::format(self.real_now);
        let client_id = self.config.client_id.clone();
        let string = format!("{client_id}|{timestamp}");
        let signature = sign_rsa(&self.config.provider_private_key, &string).unwrap_or_default();
        let mut headers = Headers::default();
        headers.push("Content-Type", "application/json");
        headers.push("X-TIMESTAMP", timestamp);
        headers.push("X-CLIENT-KEY", client_id);
        headers.push("X-SIGNATURE", signature);
        self.fly(id, None, None, demo);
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
                .token_of(self.is_demo(job))
                .as_ref()
                .is_none_or(|(_, expires)| *expires <= self.now())
    }

    /// Whether the job is a notice about one of the demo app's orders.
    fn is_demo(&self, job: &Job) -> bool {
        self.names_demo_order(&job.body)
    }

    fn names_demo_order(&self, body: &[u8]) -> bool {
        let body = String::from_utf8_lossy(body);
        self.demo_references
            .iter()
            .any(|reference| body.contains(&format!("\"{reference}\"")))
    }

    fn fly(&mut self, id: DeliveryId, job: Option<Job>, token: Option<String>, demo: bool) {
        self.count_callback();
        let lease = self.real_now.saturating_add(LEASE_MS);
        self.queue.flights.push(Flight {
            id,
            lease,
            token,
            job,
            demo,
        });
    }

    /// Deliveries that had no answer within their lease.
    pub(crate) fn expired(&self) -> Vec<DeliveryId> {
        let flights = self.queue.flights.iter();
        flights
            .filter(|f| f.lease <= self.real_now)
            .map(|f| f.id)
            .collect()
    }

    /// How many more requests may be sent now.
    fn room(&self) -> usize {
        let flights = self.config.limits.max_flights;
        flights
            .saturating_sub(self.queue.flights.len())
            .min(self.callbacks_left())
    }

    pub(crate) fn take_due(&mut self) -> Vec<Delivery> {
        let now = self.now();
        let mut out = Vec::new();
        // Whether a token is wanted: from the app, and from the demo app.
        let mut want_token = [false; 2];
        let mut later = VecDeque::new();
        for job in std::mem::take(&mut self.queue.waiting) {
            if job.due > now {
                later.push_back(job);
            } else if self.needs_token(&job) {
                want_token[usize::from(self.is_demo(&job))] = true;
                later.push_back(job);
            } else if self.room() == 0 {
                later.push_back(job);
            } else {
                let id = DeliveryId(self.next_number());
                let delivery = self.build(id, &job);
                let mut entry = self.entry(id, &job, CallbackOutcome::Waiting);
                entry.headers = self.log_headers(&delivery.headers);
                entry.curl = self.log_curl(&delivery);
                self.log_entry(entry);
                let token = delivery.headers.get("Authorization");
                let token = token.and_then(|a| a.strip_prefix("Bearer "));
                let token = token.map(str::to_string);
                let demo = self.is_demo(&job);
                self.fly(id, Some(job), token, demo);
                out.push(delivery);
            }
        }
        self.queue.waiting = later;
        for demo in [false, true] {
            if want_token[usize::from(demo)] && !self.queue.fetching_token(demo) && self.room() > 0
            {
                out.push(self.token_delivery(demo));
            }
        }
        out
    }

    pub(crate) fn delivered(&mut self, id: DeliveryId, result: &DeliveryResult) {
        let Some(at) = self.queue.flights.iter().position(|f| f.id == id) else {
            return;
        };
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
            self.token_answered(id, answer, flight.demo);
            return;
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
        let token_refused = answer.as_ref().is_some_and(|(status, _)| *status == 401)
            && code.is_some_and(|c| c.ends_with("01"));
        // Made before the token is forgotten, so that it is still hidden.
        let token = flight.token.as_deref();
        let text = match result {
            DeliveryResult::Answer { body, .. } => self.log_answer(body, token),
            DeliveryResult::Timeout => "no answer in time".into(),
            DeliveryResult::Failed(why) => self.log_answer(why.as_bytes(), token),
        };
        if token_refused {
            self.queue.set_token(flight.demo, None);
        }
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
        self.report(&job, answer, succeeded, retry_at);
    }

    /// Queues the next attempt, if the schedule has one, and says when.
    fn retry(&mut self, job: &Job) -> Option<Millis> {
        if !job.retry {
            return None;
        }
        let index = usize::try_from(job.attempt).ok()?.checked_sub(1)?;
        let schedule = self.profile_of(job).and_then(|p| p.retry_seconds);
        let waits = schedule.unwrap_or(&self.config.limits.retry_seconds);
        let wait = *waits.get(index)?;
        let due = self.now().saturating_add(wait.saturating_mul(1000));
        self.enqueue(Job {
            attempt: job.attempt + 1,
            due,
            ..job.clone()
        });
        Some(due)
    }

    fn token_answered(&mut self, id: DeliveryId, answer: Option<(u16, Value)>, demo: bool) {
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
            curl: None,
        };
        self.log_entry(entry);
        let now = self.now();
        match found {
            Some((token, seconds)) => {
                // At least a minute, so that waiting callbacks can use it.
                let life = seconds.clamp(60, 86_400) * 1000;
                let token = Some((token, now.saturating_add(life)));
                self.queue.set_token(demo, token);
            }
            None => {
                self.queue.set_token(demo, None);
                let (failed, rest): (VecDeque<Job>, VecDeque<Job>) =
                    std::mem::take(&mut self.queue.waiting)
                        .into_iter()
                        .partition(|job| {
                            job.due <= now && self.needs_token(job) && self.is_demo(job) == demo
                        });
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
                    self.report(&job, None, false, retry_at);
                }
            }
        }
    }

    /// On the caller's clock.
    pub(crate) fn next_due(&self) -> Option<Millis> {
        // With every flight in use, the next event is an answer or a lease.
        let full = self.queue.flights.len() >= self.config.limits.max_flights;
        let free_at = match self.callbacks_left() {
            0 => (self.real_now / 60_000 + 1).saturating_mul(60_000),
            _ => 0,
        };
        self.queue
            .waiting
            .iter()
            .filter(|job| {
                let fetching = self.queue.fetching_token(self.is_demo(job));
                !(full || fetching && self.needs_token(job))
            })
            .map(|job| job.due.saturating_sub(self.offset).max(free_at))
            .chain(self.queue.flights.iter().map(|f| f.lease))
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    const KEY: &str = include_str!("../../../spec/keys/rsa-private.pem");
    const OTHER: &str = include_str!("../../../spec/keys/rsa-other-private.pem");
    const PUBLIC: &str = include_str!("../../../spec/keys/rsa-public.pem");

    fn core(signing: Signing) -> Core {
        let mut config = Config::new(
            "client".into(),
            "secret".into(),
            PUBLIC.into(),
            KEY.into(),
            OTHER.into(),
            [1; 32],
        );
        config.callback_signing = signing;
        config.callback_base_url = Some("http://127.0.0.1:3000".into());
        config.limits.max_body = 100;
        Core::new(config)
    }

    /// A bill inquiry, which is not retried.
    fn inquiry(reference: &str, retry: bool) -> Notice {
        Notice {
            product: Product::Va,
            reference: reference.into(),
            path: "/v1.0/transfer-va/inquiry",
            url: None,
            body: Value::Null,
            accept: Accept::AnyOk,
            retry,
        }
    }

    fn answered(status: u16, body: &[u8]) -> DeliveryResult {
        DeliveryResult::Answer {
            status,
            body: body.to_vec(),
        }
    }

    fn ended(core: &mut Core) -> Sent {
        let sent = core.queue.ended.pop_front().expect("not reported");
        assert!(core.queue.ended.is_empty());
        sent
    }

    #[test]
    fn a_notice_with_no_retry_ends_when_there_is_no_token() {
        let mut core = core(Signing::Hmac);
        core.notify(inquiry("bill", false), None).unwrap();
        let token = core.take_due().remove(0);
        core.delivered(token.id, &answered(401, b""));
        let sent = ended(&mut core);
        assert!(!sent.succeeded && sent.retry_at.is_none() && sent.answer.is_none());
        assert_eq!(sent.reference, "bill");
    }

    #[test]
    fn a_notice_that_is_never_sent_is_reported() {
        let mut no_address = core(Signing::Rsa);
        no_address.config.callback_base_url = None;
        no_address.notify(inquiry("a", true), None).unwrap();
        assert!(!ended(&mut no_address).succeeded);

        let mut dropped = core(Signing::Rsa);
        let fault = Some(Fault::Dropped);
        dropped.notify(inquiry("a", true), fault).unwrap();
        assert_eq!(ended(&mut dropped).fault, fault);

        let mut full = core(Signing::Rsa);
        full.config.limits.max_queue = 1;
        full.notify(inquiry("old", true), None).unwrap();
        full.notify(inquiry("new", true), None).unwrap();
        assert_eq!(ended(&mut full).reference, "old");
        assert_eq!(full.callbacks[0].outcome, CallbackOutcome::NotSent);
    }

    #[test]
    fn a_product_gets_the_parsed_answer_and_what_comes_next() {
        let mut core = core(Signing::Rsa);
        let mut send = |retry, result: DeliveryResult| {
            core.notify(inquiry("a", retry), None).unwrap();
            let delivery = core.take_due().pop().unwrap();
            core.delivered(delivery.id, &result);
            ended(&mut core)
        };
        let sent = send(false, answered(200, br#"{"a":1}"#));
        assert!(sent.succeeded);
        assert_eq!(sent.answer, Some((200, serde_json::json!({ "a": 1 }))));
        let large = format!("\"{}\"", "a".repeat(200));
        let sent = send(false, answered(200, large.as_bytes()));
        assert_eq!(sent.answer, Some((200, Value::Null)));
        let sent = send(true, DeliveryResult::Timeout);
        assert_eq!(sent.retry_at, Some(120_000));
        assert_eq!(sent.answer, None);
    }

    #[test]
    fn flights_and_callbacks_a_minute_are_bounded() {
        let mut core = core(Signing::Rsa);
        core.config.limits.max_flights = 2;
        core.config.limits.callbacks_per_minute = 3;
        core.notify(inquiry("a", false), Some(Fault::Concurrent))
            .unwrap();
        let first = core.take_due();
        assert_eq!(first.len(), 2);
        // Only an answer or a lease can free a flight.
        assert_eq!(core.next_due(), Some(LEASE_MS));
        for delivery in first {
            core.delivered(delivery.id, &answered(200, b"{}"));
        }
        let second = core.take_due();
        assert_eq!(second.len(), 1);
        core.delivered(second[0].id, &answered(200, b"{}"));
        // Moving the simulated clock does not free the real minute.
        core.advance(3600).unwrap();
        assert!(core.take_due().is_empty());
        assert_eq!(core.next_due(), Some(60_000));
        core.set_now(60_000);
        assert_eq!(core.take_due().len(), 2);
    }
}
