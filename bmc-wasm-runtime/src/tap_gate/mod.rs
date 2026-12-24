//! Which tap a widget's install or uninstall request answers.
//!
//! A widget may change what is installed only in answer to the user:
//! each tap the host resolved to a click allows one request,
//! made while the click is in hand or through a fetch started then.
//! A widget nobody touches can neither show a prompt nor have a package unpacked.

use std::collections::HashMap;

use bmc_wasm_protocol::FetchRequestId;

#[cfg(test)]
mod tests;

/// Taps are numbered as their frames land, so a later tap is a larger number.
#[derive(Debug, Default)]
pub(crate) struct TapGate {
    taps: u64,
    in_hand: bool,
    /// Whether the render that reads the click in hand has yet to start.
    unread: bool,
    /// The latest tap a request used; it and every earlier tap are spent.
    spent: u64,
    /// The tap each fetch started under, so a request from its callback can answer it.
    fetches: HashMap<FetchRequestId, u64>,
}

impl TapGate {
    /// A frame landed, holding a click or not, in place of the frame before.
    pub(crate) fn frame(&mut self, clicked: bool) {
        if clicked {
            self.taps += 1;
        }
        self.in_hand = clicked;
        self.unread = clicked;
    }

    /// A render started. The guest reads a click in the first render after its frame,
    /// so a click still in hand at the next one is dropped, tree or no tree.
    pub(crate) fn render_started(&mut self) {
        self.in_hand &= std::mem::take(&mut self.unread);
    }

    /// Spends the tap in hand on a request: `false` when there is none to spend.
    pub(crate) fn spend(&mut self) -> bool {
        let Some(tap) = self.unspent() else {
            return false;
        };
        self.spent = tap;
        true
    }

    /// Lets the fetch `request_id`, starting now, carry the tap in hand.
    /// `live` tells which earlier fetches still hold a body a request could take.
    pub(crate) fn fetch_started(
        &mut self,
        request_id: FetchRequestId,
        live: impl Fn(FetchRequestId) -> bool,
    ) {
        let Some(tap) = self.unspent() else {
            return;
        };
        let spent = self.spent;
        self.fetches
            .retain(|&earlier, &mut its_tap| its_tap > spent && live(earlier));
        self.fetches.insert(request_id, tap);
    }

    /// Spends the tap the fetch `request_id` started under: `false` when it carried none,
    /// or a request has spent that tap or a later one.
    pub(crate) fn spend_fetch(&mut self, request_id: FetchRequestId) -> bool {
        match self.fetches.remove(&request_id) {
            Some(tap) if tap > self.spent => {
                self.spent = tap;
                true
            }
            Some(_) | None => false,
        }
    }

    fn unspent(&self) -> Option<u64> {
        (self.in_hand && self.taps > self.spent).then_some(self.taps)
    }
}
