//! The simulated SNAP provider. It opens no socket, reads no clock and makes no
//! random numbers: the program around it passes these in. See `docs/design.md`.

mod config;
mod core;
mod delivery;
mod demo;
mod http;
pub mod notice;
mod products;
pub mod provider;
mod snap;
mod time;
mod view;

pub use crate::config::{Config, ConfigError, Limits, Signing};
pub use crate::delivery::{Delivery, DeliveryId, DeliveryResult, Fault};
pub use crate::demo::{DemoAction, DemoApp, DemoConfig, DemoOrder};
pub use crate::http::{Headers, Request, Response};
pub use crate::products::{debit, qris, transfer, va, Product};
// What `check` shares with the provider.
pub use crate::config::url_path;
pub use crate::time::format as timestamp;
pub use crate::view::{CallbackEntry, CallbackOutcome, Money, PaymentView, RequestEntry, View};

use crate::core::Core;
use crate::products::Products;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Milliseconds since 1970-01-01 UTC.
pub type Millis = u64;

/// The longest delay a forced timeout may ask for.
const MAX_DELAY_MS: u64 = 60_000;

/// The amount of a `Command::Sample` payment.
const SAMPLE_AMOUNT: &str = "25000.00";

/// What the provider replies next, in place of its normal answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NextReply {
    /// Nothing is done; the reply is this HTTP status and SNAP case code.
    /// A general error is status 500, case 0.
    Error { status: u16, case: u8 },
    /// The request is carried out, but the reply is `504` after a delay of at
    /// most 60 seconds.
    Timeout { delay_ms: u64 },
    /// The request is carried out, and the reply says it is still in progress.
    Pending,
}

/// An action from the screen, the command line or a test.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Moves the simulated clock forward, 10 years ahead at most.
    AdvanceClock {
        seconds: u64,
    },
    /// Makes a payment of `product` as the app's create call would, for a
    /// screen whose developer has no app yet. No app request is logged.
    Sample {
        product: Product,
    },
    /// Changes the next reply to the app, or with `null` clears the change.
    NextReply {
        reply: Option<NextReply>,
    },
    /// Removes payments, tokens, logs and waiting callbacks.
    Reset,
    Qris(qris::Command),
    Va(va::Command),
    Debit(debit::Command),
    Transfer(transfer::Command),
}

/// What a command did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    /// The payment the command acted on.
    pub reference_no: Option<String>,
    /// Anything else the product wants to tell the caller.
    pub data: serde_json::Value,
}

/// Why a command was refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandError {
    NotFound,
    NotAllowed(String),
    Invalid(String),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::NotFound => f.write_str("there is no such payment"),
            CommandError::NotAllowed(why) | CommandError::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for CommandError {}

/// The simulated provider. It can be saved and loaded with serde; the saved
/// form holds the keys, so store it like a secret.
#[derive(Clone, Serialize, Deserialize)]
pub struct Sandbox {
    core: Core,
    products: Products,
}

impl fmt::Debug for Sandbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sandbox")
            .field("config", &self.core.config)
            .finish_non_exhaustive()
    }
}

impl Sandbox {
    pub fn new(config: Config) -> Result<Sandbox, ConfigError> {
        config.check()?;
        Ok(Sandbox {
            core: Core::new(config),
            products: Products::default(),
        })
    }

    /// The settings in use.
    pub fn config(&self) -> &Config {
        &self.core.config
    }

    /// Changes the settings and keeps the state. The app's access token is
    /// dropped, as it may come from another address.
    pub fn set_config(&mut self, config: Config) -> Result<(), ConfigError> {
        config.check()?;
        self.core.config = config;
        self.core.queue.forget_token();
        Ok(())
    }

    /// A request from the developer's app to the provider.
    pub fn handle(&mut self, request: &Request, now: Millis) -> Response {
        self.core.set_now(now);
        snap::handle(&mut self.core, &mut self.products, request)
    }

    /// An action from the screen, the command line or a test.
    pub fn command(&mut self, command: Command, now: Millis) -> Result<Outcome, CommandError> {
        self.core.set_now(now);
        if !self.core.count_command() {
            let why = "too many commands in one minute";
            return Err(CommandError::NotAllowed(why.into()));
        }
        let done = self.run(command);
        self.settle();
        done
    }

    fn run(&mut self, command: Command) -> Result<Outcome, CommandError> {
        match command {
            Command::AdvanceClock { seconds } => self.core.advance(seconds)?,
            Command::NextReply { reply } => {
                if let Some(NextReply::Error { status, case }) = reply {
                    if !(400..600).contains(&status) || case > 99 {
                        return Err(CommandError::Invalid(
                            "the status must be 400 to 599 and the case 0 to 99".into(),
                        ));
                    }
                }
                if let Some(NextReply::Timeout { delay_ms }) = reply {
                    if delay_ms > MAX_DELAY_MS {
                        return Err(CommandError::Invalid(
                            "the delay must be 60000 ms or less".into(),
                        ));
                    }
                }
                self.core.next_reply = reply;
            }
            Command::Sample { product } => return self.sample(product),
            Command::Reset => {
                self.core.reset();
                self.products = Products::default();
            }
            Command::Qris(c) => return self.products.qris.command(&mut self.core, c),
            Command::Va(c) => return self.products.va.command(&mut self.core, c),
            Command::Debit(c) => return self.products.debit.command(&mut self.core, c),
            Command::Transfer(c) => return self.products.transfer.command(&mut self.core, c),
        }
        Ok(Outcome::default())
    }

    fn sample(&mut self, product: Product) -> Result<Outcome, CommandError> {
        let own = format!("sample-{}", self.core.next_number());
        let now = self.core.now();
        let (path, body) = demo::create_request(product, &own, SAMPLE_AMOUNT, now);
        let missing = || CommandError::NotAllowed("this product is not available yet".into());
        let (_, run) = self.products.route("POST", path).ok_or_else(missing)?;
        let call = snap::Call {
            body,
            external_id: self.core.external_id(),
        };
        let done = self
            .products
            .run(run, &mut self.core, &call)
            .map_err(|_| CommandError::NotAllowed("the sample payment was refused".into()))?;
        let reference = done
            .body
            .get("referenceNo")
            .or_else(|| done.body.get("virtualAccountData")?.get("virtualAccountNo"))
            .and_then(serde_json::Value::as_str);
        Ok(Outcome {
            reference_no: reference.map(String::from),
            data: serde_json::Value::Null,
        })
    }

    /// Requests that must be sent to the app now. They may be sent at once.
    pub fn take_due(&mut self, now: Millis) -> Vec<Delivery> {
        self.core.set_now(now);
        for id in self.core.expired() {
            self.delivered(id, DeliveryResult::Timeout, now);
        }
        let due = self.core.take_due();
        self.settle();
        due
    }

    /// Names the orders of a `DemoApp` that stands beside the developer's app.
    /// Their callbacks carry a token the demo app issued, never the other's.
    pub fn set_demo_orders<'a>(&mut self, orders: impl IntoIterator<Item = &'a DemoOrder>) {
        self.core.demo_references = orders
            .into_iter()
            .flat_map(|o| std::iter::once(&o.partner_reference_no).chain(&o.reference_no))
            .cloned()
            .collect();
    }

    /// Whether the delivery `id`, not yet answered, is for the demo app.
    pub fn for_demo(&self, id: DeliveryId) -> bool {
        self.core.queue.for_demo(id)
    }

    /// What the app answered. An unknown or repeated `id` changes nothing.
    pub fn delivered(&mut self, id: DeliveryId, result: DeliveryResult, now: Millis) {
        self.core.set_now(now);
        self.core.delivered(id, &result);
        self.settle();
    }

    /// Tells the products how their notices ended.
    fn settle(&mut self) {
        while let Some(sent) = self.core.queue.ended.pop_front() {
            self.products.delivered(&mut self.core, &sent);
        }
    }

    /// When to call `take_due` next, on the caller's clock.
    pub fn next_due(&self) -> Option<Millis> {
        self.core.next_due()
    }

    /// What a screen shows. Contains no key, secret or access token.
    pub fn view(&self, now: Millis) -> View {
        let now = self.core.at(now);
        view::build(&self.core, self.products.payments(now), now)
    }
}
