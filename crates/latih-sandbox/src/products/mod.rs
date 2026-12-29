//! One module for each product. A product is added by filling its own file and
//! `tests/<product>.rs`; no shared file changes. `payment` holds the rules that
//! the products with payments share.
//!
//! # What a product module provides
//!
//! - `State`: everything it stores. `Default`, serde, no key or token. Keep
//!   every list at or below `core.config.limits.max_payments` with
//!   `core::push_bounded`.
//! - `Command`: its actions, `#[serde(tag = "action", rename_all = "snake_case")]`.
//!   In JSON a command is `{"type":"va","action":"pay",...}`.
//! - `State::ROUTES`: the SNAP routes the app calls. Before `run`, the shared
//!   code has checked the size, rate, signature, token, headers and
//!   `X-EXTERNAL-ID`, and `call.body` is a JSON object. `run` returns
//!   `Success` (any 2xx status, case 00) or `Fail(status, case)`; the shared
//!   code writes `responseCode` and `responseMessage`.
//! - `State::command`: runs a `Command`.
//! - `State::payments`: one `PaymentView` for each payment at the simulated time
//!   `now`, with the commands allowed on it as `actions`.
//! - `State::delivered`: how one attempt at one of its notices ended. `Sent`
//!   holds the parsed answer (the bill of a virtual account inquiry, say), when
//!   the next attempt is, and the fault. It is called for every end: answered,
//!   timed out, not sent, dropped, or no access token. `retry_at: None` means
//!   no other attempt follows.
//!
//! # What the shared code offers
//!
//! `core.now()`, `core.reference()`, `core.external_id()`, `core.config` (for
//! `public_url` and `limits`), `call.text / required / money / time`, and
//! `core.notify(Notice, Option<Fault>)` to call the app. A notice carries its
//! own success codes, whether it is retried, and where its amount and status
//! are so that the faults can change them.

pub mod debit;
pub(crate) mod payment;
pub mod qris;
pub mod transfer;
pub mod va;

use crate::core::Core;
use crate::delivery::Sent;
use crate::snap::{Call, Fail, Handler, Route, Success};
use crate::view::PaymentView;
use crate::Millis;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Product {
    Qris,
    Va,
    Debit,
    Transfer,
}

/// SNAP `transactionStatusDesc` for `latestTransactionStatus`.
pub(crate) fn status_text(status: &str) -> &'static str {
    match status {
        "00" => "success",
        "01" => "initiated",
        "02" => "paying",
        "03" => "pending",
        "04" => "refunded",
        "05" => "canceled",
        "06" => "failed",
        "08" => "expired",
        "09" => "rejected",
        _ => "not found",
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Products {
    pub qris: qris::State,
    pub va: va::State,
    pub debit: debit::State,
    pub transfer: transfer::State,
}

/// The function of one route, whichever product it belongs to.
#[derive(Clone, Copy)]
pub(crate) enum Run {
    Qris(Handler<qris::State>),
    Va(Handler<va::State>),
    Debit(Handler<debit::State>),
    Transfer(Handler<transfer::State>),
}

impl Products {
    /// The service code and function for a method and path.
    pub fn route(&self, method: &str, path: &str) -> Option<(&'static str, Run)> {
        fn find<S>(
            routes: &[Route<S>],
            method: &str,
            path: &str,
            run: fn(Handler<S>) -> Run,
        ) -> Option<(&'static str, Run)> {
            routes
                .iter()
                .find(|r| r.method == method && r.path == path)
                .map(|r| (r.service, run(r.run)))
        }
        find(qris::State::ROUTES, method, path, Run::Qris)
            .or_else(|| find(va::State::ROUTES, method, path, Run::Va))
            .or_else(|| find(debit::State::ROUTES, method, path, Run::Debit))
            .or_else(|| find(transfer::State::ROUTES, method, path, Run::Transfer))
    }

    pub fn run(&mut self, run: Run, core: &mut Core, call: &Call) -> Result<Success, Fail> {
        match run {
            Run::Qris(f) => f(&mut self.qris, core, call),
            Run::Va(f) => f(&mut self.va, core, call),
            Run::Debit(f) => f(&mut self.debit, core, call),
            Run::Transfer(f) => f(&mut self.transfer, core, call),
        }
    }

    pub fn payments(&self, now: Millis) -> Vec<PaymentView> {
        let mut all = self.qris.payments(now);
        all.extend(self.va.payments(now));
        all.extend(self.debit.payments(now));
        all.extend(self.transfer.payments(now));
        all
    }

    pub fn delivered(&mut self, core: &mut Core, sent: &Sent) {
        match sent.product {
            Product::Qris => self.qris.delivered(core, sent),
            Product::Va => self.va.delivered(core, sent),
            Product::Debit => self.debit.delivered(core, sent),
            Product::Transfer => self.transfer.delivered(core, sent),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::status_text;

    #[test]
    fn every_status_has_its_name() {
        for (status, name) in [
            ("00", "success"),
            ("01", "initiated"),
            ("02", "paying"),
            ("03", "pending"),
            ("04", "refunded"),
            ("05", "canceled"),
            ("06", "failed"),
            ("07", "not found"),
            ("08", "expired"),
            ("09", "rejected"),
        ] {
            assert_eq!(status_text(status), name, "{status}");
        }
    }
}
