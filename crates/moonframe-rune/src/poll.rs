//! Bounded provider delivery before Rune runs input handlers.

// keep-sorted start
#[path = "../../moonframe/src/app/hub/budget.rs"]
mod budget;
#[cfg(all(test, unix))]
mod tests;
// keep-sorted end

use super::{Data, Error, Event, PROVIDER, Ui};

impl Ui {
    /// Keep just one notification across polls. Do not open a latest mailbox
    /// until its turn, since the worker can still replace or cancel it.
    pub(super) fn take_events(&mut self) -> bool {
        let Some(mut event) = self.pending_event.take().or_else(|| self.receive_event()) else {
            return false;
        };
        let mut budget = budget::Budget::new();
        let mut changed = false;
        let mut captured = false;
        // Side-by-side feeds paint their first ready snapshots together.
        // Allow only the leading pair of latest notifications to cross the
        // time limit. Never wait for the second or open its mailbox early.
        let mut pair = matches!(event, Event::Newest { .. });
        loop {
            changed |= self.apply_event(event, &mut captured);
            let Some(next) = self.receive_event() else {
                // A later send wakes the host via provider_events.
                break;
            };
            if budget.spent() && !(pair && matches!(next, Event::Newest { .. })) {
                self.pending_event = Some(next);
                break;
            }
            pair = false;
            event = next;
        }
        changed
    }

    fn receive_event(&self) -> Option<Event> {
        self.events.as_ref()?.try_recv().ok()
    }

    fn apply_event(&mut self, event: Event, captured: &mut bool) -> bool {
        match event {
            Event::Published { provider, data } | Event::PublishedTo { provider, data, .. } => {
                self.workspace_mut().set_host(&provider, data);
            },
            // The newest there is by now, not what was first sent.
            Event::Newest { provider, newest } => {
                tracing::trace!(target: "moonframe::interaction",
                    at_us=%moonframe_core::perf::unix_micros(), renderer="rune",
                    stage="mailbox_drain", provider=%provider.escape_debug());
                let Some((data, input)) = newest.take_causal() else {
                    return false;
                };
                if !*captured && matches!(data, Data::VirtualList(_)) {
                    let workspace = self.workspace();
                    for list in self.lists.borrow_mut().values_mut() {
                        list.anchor = list.top_anchor(&workspace);
                    }
                    *captured = true;
                }
                moonframe_providers::Accepted::apply(
                    input,
                    &mut self.workspace_mut(),
                    &provider,
                    data,
                );
            },
            Event::Link { provider, link } => {
                self.links.insert(provider, link.data());
                self.workspace_mut()
                    .set_host("links", Data::Map(self.links.clone()));
            },
            Event::Failed { provider, problem } => {
                tracing::warn!("provider {provider}: {problem}");
                let problem = Error::new(format!("provider failed: {problem}"));
                self.workspace_mut().clear_host(&provider, Some(problem));
            },
            // Shared only as it changes: a static provider's re-read is no news.
            Event::State { provider, state } => {
                let data = state.data();
                // One sent before its folder went comes after the reload
                // that forgot it: it stays forgotten.
                let found = self
                    .providers
                    .as_ref()
                    .is_some_and(|providers| providers.discovered().any(|name| name == provider));
                if found && self.run_states.get(&provider) != Some(&data) {
                    self.run_states.insert(provider, data);
                    self.workspace_mut()
                        .set_host("providers", Data::Map(self.run_states.clone()));
                }
            },
            // Rune has one main window: a reply goes there, whichever
            // window's message it answers.
            Event::Sent {
                provider, to, msg, ..
            } => {
                self.workspace_mut()
                    .send(&format!("{PROVIDER}{provider}"), &to, msg);
            },
        }
        true
    }
}
