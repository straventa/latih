//! What every product shares: the clock, references, tokens, `X-EXTERNAL-ID`,
//! the logs and the callback queue.

use crate::delivery::Queue;
use crate::time::{jakarta_day, MAX_TIME};
use crate::view::{CallbackEntry, RequestEntry};
use crate::{Config, Millis, NextReply};
use latih_core::sign_hmac;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Access tokens start with this, so that logs can hide them.
pub(crate) const TOKEN_PREFIX: &str = "latih-at-";
pub(crate) const TOKEN_SECONDS: u64 = 900;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Core {
    pub config: Config,
    /// The caller's clock at the latest call.
    pub real_now: Millis,
    pub offset: Millis,
    counter: u64,
    /// Token and the time it expires.
    tokens: VecDeque<(String, Millis)>,
    external_day: u64,
    /// `X-PARTNER-ID` and `X-EXTERNAL-ID`.
    external_ids: VecDeque<(String, String)>,
    /// The minute, and the requests seen in it.
    rate: (u64, u32),
    pub next_reply: Option<NextReply>,
    pub requests: VecDeque<RequestEntry>,
    pub callbacks: VecDeque<CallbackEntry>,
    pub queue: Queue,
}

/// Adds `item`, dropping the oldest ones beyond `max`.
pub(crate) fn push_bounded<T>(list: &mut VecDeque<T>, item: T, max: usize) {
    list.push_back(item);
    while list.len() > max {
        list.pop_front();
    }
}

impl Core {
    pub fn new(config: Config) -> Self {
        Core {
            config,
            real_now: 0,
            offset: 0,
            counter: 0,
            tokens: VecDeque::new(),
            external_day: 0,
            external_ids: VecDeque::new(),
            rate: (0, 0),
            next_reply: None,
            requests: VecDeque::new(),
            callbacks: VecDeque::new(),
            queue: Queue::default(),
        }
    }

    /// Keeps the clock offset and the counter, so that references stay unique.
    pub fn reset(&mut self) {
        let (real_now, offset, counter) = (self.real_now, self.offset, self.counter);
        *self = Core::new(self.config.clone());
        (self.real_now, self.offset, self.counter) = (real_now, offset, counter);
    }

    pub fn set_now(&mut self, real_now: Millis) {
        self.real_now = real_now;
    }

    pub fn advance(&mut self, seconds: u64) {
        self.offset = self
            .offset
            .saturating_add(seconds.saturating_mul(1000))
            .min(MAX_TIME);
    }

    /// The simulated time for the caller's `real_now`.
    pub fn at(&self, real_now: Millis) -> Millis {
        real_now.saturating_add(self.offset).min(MAX_TIME)
    }

    /// The simulated time now.
    pub fn now(&self) -> Millis {
        self.at(self.real_now)
    }

    /// A number never used before.
    pub fn next_number(&mut self) -> u64 {
        self.counter = self.counter.wrapping_add(1);
        self.counter
    }

    /// Letters and digits from HMAC(seed, counter).
    fn random(&mut self, label: &str, length: usize) -> String {
        let seed: String = self
            .config
            .seed
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let number = self.next_number();
        // A 64 character secret is never blank or a PEM, so this cannot fail.
        sign_hmac(&seed, &format!("{label}:{number}"))
            .unwrap_or_default()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(length)
            .collect()
    }

    /// A new reference number for a payment or refund.
    pub fn reference(&mut self) -> String {
        self.random("reference", 20)
    }

    /// A token that no list holds, as `issue_token` would make one.
    pub fn unissued_token(&mut self) -> String {
        format!("{TOKEN_PREFIX}{}", self.random("token", 40))
    }

    /// A new `X-EXTERNAL-ID` for a callback: digits only.
    pub fn external_id(&mut self) -> String {
        format!("{}{:06}", self.now(), self.next_number() % 1_000_000)
    }

    pub fn issue_token(&mut self) -> String {
        let token = self.unissued_token();
        let now = self.now();
        self.tokens.retain(|(_, expires)| *expires > now);
        let expires = now.saturating_add(TOKEN_SECONDS * 1000);
        let max = self.config.limits.max_tokens;
        push_bounded(&mut self.tokens, (token.clone(), expires), max);
        token
    }

    pub fn token_is_live(&self, token: &str) -> bool {
        let now = self.now();
        self.tokens
            .iter()
            .any(|(t, expires)| t == token && *expires > now)
    }

    /// False if the ID was already used today.
    pub fn use_external_id(&mut self, partner: &str, id: &str) -> bool {
        let day = jakarta_day(self.now());
        // A later day forgets the old IDs. The clock never goes back on purpose.
        if day > self.external_day {
            self.external_day = day;
            self.external_ids.clear();
        }
        if self
            .external_ids
            .iter()
            .any(|(p, i)| p == partner && i == id)
        {
            return false;
        }
        let max = self.config.limits.max_external_ids;
        push_bounded(&mut self.external_ids, (partner.into(), id.into()), max);
        true
    }

    /// False if this request is over the rate limit.
    pub fn count_request(&mut self) -> bool {
        let minute = self.real_now / 60_000;
        if self.rate.0 != minute {
            self.rate = (minute, 0);
        }
        self.rate.1 = self.rate.1.saturating_add(1);
        self.rate.1 <= self.config.limits.requests_per_minute
    }
}
