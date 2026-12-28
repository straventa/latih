//! What every product shares: the clock, references, tokens, `X-EXTERNAL-ID`,
//! the logs and the callback queue.

use crate::delivery::Queue;
use crate::provider::{self, Profile};
use crate::time::{jakarta_day, MAX_TIME};
use crate::view::{CallbackEntry, RequestEntry};
use crate::{CommandError, Config, Millis, NextReply, Product};
use latih_core::sign_hmac;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Access tokens start with this, so that logs can hide them.
pub(crate) const TOKEN_PREFIX: &str = "latih-at-";
pub(crate) const TOKEN_SECONDS: u64 = 900;
/// How far the simulated clock can be ahead: 10 years.
const MAX_OFFSET: Millis = 10 * 365 * 86_400 * 1000;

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
    requests_seen: Window,
    commands_seen: Window,
    callbacks_sent: Window,
    pub next_reply: Option<NextReply>,
    pub requests: VecDeque<RequestEntry>,
    pub callbacks: VecDeque<CallbackEntry>,
    pub queue: Queue,
    /// References of the demo app's orders: it receives their callbacks.
    #[serde(default)]
    pub demo_references: Vec<String>,
}

/// A real minute, and what was counted in it.
type Window = (u64, u32);

/// Counts one more. False if that is over `max` in this minute.
fn count(window: &mut Window, now: Millis, max: u32) -> bool {
    let minute = now / 60_000;
    if window.0 != minute {
        *window = (minute, 0);
    }
    window.1 = window.1.saturating_add(1);
    window.1 <= max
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
            requests_seen: (0, 0),
            commands_seen: (0, 0),
            callbacks_sent: (0, 0),
            next_reply: None,
            requests: VecDeque::new(),
            callbacks: VecDeque::new(),
            queue: Queue::default(),
            demo_references: Vec::new(),
        }
    }

    /// Keeps the clock offset, the counter (so that references stay unique) and
    /// the rate counts (so that a reset does not get around them).
    pub fn reset(&mut self) {
        let old = std::mem::replace(self, Core::new(self.config.clone()));
        (self.real_now, self.offset, self.counter) = (old.real_now, old.offset, old.counter);
        self.requests_seen = old.requests_seen;
        self.commands_seen = old.commands_seen;
        self.callbacks_sent = old.callbacks_sent;
    }

    pub fn set_now(&mut self, real_now: Millis) {
        self.real_now = real_now;
    }

    pub fn advance(&mut self, seconds: u64) -> Result<(), CommandError> {
        let offset = self.offset.saturating_add(seconds.saturating_mul(1000));
        if offset > MAX_OFFSET {
            return Err(CommandError::Invalid(
                "the clock can be moved 10 years ahead at most".into(),
            ));
        }
        self.offset = offset;
        Ok(())
    }

    /// The simulated time for the caller's `real_now`.
    pub fn at(&self, real_now: Millis) -> Millis {
        real_now.saturating_add(self.offset).min(MAX_TIME)
    }

    /// The provider's profile of a product.
    pub fn profile(&self, product: Product) -> Option<&'static Profile> {
        provider::find(self.config.provider.as_deref()?, product)
    }

    /// How long a payment of `product` is open when the app gives no time.
    pub fn open_ms(&self, product: Product, default: u64) -> u64 {
        self.profile(product)
            .and_then(|p| p.open_ms)
            .unwrap_or(default)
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

    /// 12 digits for a virtual account number the app did not choose.
    pub fn customer_no(&mut self) -> String {
        let text = self.random("customer", 40);
        let number = text.bytes().fold(0u64, |n, byte| {
            n.wrapping_mul(131).wrapping_add(u64::from(byte))
        });
        format!("{:012}", number % 1_000_000_000_000)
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
        let max = self.config.limits.requests_per_minute;
        count(&mut self.requests_seen, self.real_now, max)
    }

    /// False if this command is over the rate limit, which is that of requests.
    pub fn count_command(&mut self) -> bool {
        let max = self.config.limits.requests_per_minute;
        count(&mut self.commands_seen, self.real_now, max)
    }

    pub fn count_callback(&mut self) {
        let max = self.config.limits.callbacks_per_minute;
        count(&mut self.callbacks_sent, self.real_now, max);
    }

    /// How many more calls to the app this real minute allows.
    pub fn callbacks_left(&self) -> usize {
        let (minute, sent) = self.callbacks_sent;
        let sent = if minute == self.real_now / 60_000 {
            sent
        } else {
            0
        };
        let left = self.config.limits.callbacks_per_minute.saturating_sub(sent);
        usize::try_from(left).unwrap_or(usize::MAX)
    }
}
