//! Transfers and account checks. Not written yet; see the contract in `products/mod.rs`.

use crate::core::Core;
use crate::delivery::Sent;
use crate::snap::Route;
use crate::view::PaymentView;
use crate::{CommandError, DeliveryResult, Millis, Outcome};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct State {}

/// No actions yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {}

impl State {
    pub(crate) const ROUTES: &'static [Route<State>] = &[];

    pub(crate) fn command(
        &mut self,
        _core: &mut Core,
        command: Command,
    ) -> Result<Outcome, CommandError> {
        match command {}
    }

    pub(crate) fn payments(&self, _now: Millis) -> Vec<PaymentView> {
        Vec::new()
    }

    pub(crate) fn delivered(&mut self, _core: &mut Core, _sent: &Sent, _result: &DeliveryResult) {}
}
