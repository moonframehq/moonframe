//! The agent an app's first chat starts with, under `[settings] agent =
//! "recent"`: of those installed, the one the user had a chat with last,
//! wherever that was. One not used for months may be signed out by now.
//!
//! It is looked for until found, only while the app has no chats, then kept
//! across launches, so using another agent elsewhere changes nothing here.

use {
    crate::{State, missing},
    serde_json::Value,
};

/// The setting that asks for it, in place of an agent's name.
pub(crate) const RECENT: &str = "recent";

pub(crate) struct Recent {
    /// The setting asks for it.
    on: bool,
    agent: Option<String>,
    /// Tells the agents used on this computer, the last one first.
    pub(crate) used: fn() -> Vec<&'static str>,
}

impl Default for Recent {
    fn default() -> Self {
        Self {
            on: false,
            agent: None,
            used: || {
                moonframe_providers::program::home()
                    .map(|home| moonframe_past::latest(&home))
                    .unwrap_or_default()
            },
        }
    }
}

impl Recent {
    pub(crate) fn restore(settings: &Value, saved: &Value) -> Self {
        Self {
            on: settings["agent"] == RECENT,
            agent: saved.as_str().map(str::to_owned),
            ..Self::default()
        }
    }

    pub(crate) fn record(&self) -> Option<&str> {
        self.agent.as_deref()
    }

    /// Keeps the first of the agents `used` that is `installed`, unless one is
    /// kept already: two looks may run at once. Whether it did.
    pub(crate) fn keep(&mut self, used: &[&str], installed: &[String]) -> bool {
        if self.agent.is_some() {
            return false;
        }
        let Some(agent) = used
            .iter()
            .find(|agent| installed.iter().any(|one| one == *agent))
        else {
            return false;
        };
        self.agent = Some((*agent).to_owned());
        true
    }
}

impl State {
    /// How to tell the agents used, while the first chat's is to be found.
    pub(crate) fn wants_recent(&self) -> Option<fn() -> Vec<&'static str>> {
        let recent = &self.recent;
        let wanted = recent.on && recent.agent.is_none() && self.chats.is_empty();
        wanted.then_some(recent.used)
    }

    /// The agent new chats start with here: the one kept, else `chosen`, the
    /// app's setting, else one that is installed.
    pub(crate) fn default_agent<'a>(&'a self, chosen: &'a str) -> &'a str {
        let kept = self.recent.agent.as_deref().filter(|agent| {
            // With none known yet, it is the likeliest still.
            self.recent.on && (self.agents.is_empty() || self.agents.iter().any(|one| one == agent))
        });
        missing::default(kept.unwrap_or(chosen), &self.agents)
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
