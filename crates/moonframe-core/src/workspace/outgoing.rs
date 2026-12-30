//! What mods sent to providers and asked of the app, for the host to take.

use super::*;

impl Workspace {
    /// Pending destinations in dispatch order. A host can check whether a
    /// whole batch can go to existing workers without starting a provider.
    pub fn outbox_targets(&self) -> impl Iterator<Item = &str> {
        self.outbox.iter().map(|(name, ..)| name.as_str())
    }

    /// Messages mods sent to providers since the last call, as
    /// `(provider, sending module, message)`.
    pub fn take_outbox(&mut self) -> Vec<(String, String, Data)> {
        causal::drained(&self.trace);
        std::mem::take(&mut self.outbox)
    }

    /// Makes `problem` the module `name`'s update error: what it asked of
    /// the app could not be done.
    pub fn refuse(&mut self, name: &str, problem: Error) {
        if let Some(slot) = self.slot_mut(name) {
            slot.update_error = Some(problem);
        }
    }

    /// Whether mods sent providers, or asked the app, something not taken
    /// yet: a redraw that ran mods (an instance told its new window) may
    /// leave some for the app to pass on.
    pub fn has_outgoing(&self) -> bool {
        !self.outbox.is_empty() || !self.requests.is_empty()
    }

    /// What modules asked of the app since the last call, as `(sending
    /// module, request)`, in the order they asked.
    pub fn take_requests(&mut self) -> Vec<(String, Request)> {
        std::mem::take(&mut self.requests)
    }
}
