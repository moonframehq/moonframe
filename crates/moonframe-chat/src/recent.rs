//! The agent new chats start with, as `[settings] agent` has it: one by name,
//! or under `"recent"`, of those installed, the one the user had a chat with
//! last, wherever that was. One not used for months may be signed out by now.
//!
//! That is looked for only while the app has no chats and the user picked no
//! agent here, then kept across launches, so using another agent elsewhere
//! changes nothing.

use {
    crate::{State, missing},
    herdr_chat_protocol::Agent,
    serde_json::Value,
};

/// The setting that asks for the agent used last, in place of a name.
const RECENT: &str = "recent";
/// The agent where the setting names none, or none was used.
const FALLBACK: &str = "claude";

pub(crate) enum DefaultAgent {
    Named(String),
    Recent(Recent),
}

/// How far the look for the agent used last is.
pub(crate) enum Recent {
    /// The agents used on this computer are not known.
    Unknown,
    /// The agents used, the last one first: none of them was installed yet.
    Used(Vec<Agent>),
    /// The one new chats start with from now on.
    Kept(Agent),
}

impl Default for DefaultAgent {
    fn default() -> Self {
        Self::Named(FALLBACK.to_owned())
    }
}

impl DefaultAgent {
    /// From `[settings] agent` and what [`Self::record`] saved.
    pub(crate) fn restore(setting: &Value, saved: &Value) -> Self {
        match setting.as_str() {
            Some(RECENT) => Self::Recent(
                saved
                    .as_str()
                    .and_then(|agent| agent.parse().ok())
                    .map_or(Recent::Unknown, Recent::Kept),
            ),
            Some(name) => Self::Named(name.to_owned()),
            None => Self::default(),
        }
    }

    pub(crate) fn record(&self) -> Option<&'static str> {
        match self {
            Self::Recent(Recent::Kept(agent)) => Some(agent.wire_name()),
            Self::Recent(Recent::Unknown | Recent::Used(_)) | Self::Named(_) => None,
        }
    }

    /// The agent it stands for, installed or not.
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Named(name) => name,
            Self::Recent(Recent::Kept(agent)) => agent.wire_name(),
            Self::Recent(Recent::Unknown | Recent::Used(_)) => FALLBACK,
        }
    }
}

/// The agents used on this computer, the last one first. It reads files, so
/// never on the main thread.
pub(crate) fn used() -> Vec<Agent> {
    let Some(home) = moonframe_providers::program::home() else {
        return Vec::new();
    };
    moonframe_past::latest(&home)
        .into_iter()
        .filter_map(|agent| agent.parse().ok())
        .collect()
}

impl State {
    /// Whether the agent used last still matters: once there is a chat, or the
    /// user picked an agent, new ones start as they did.
    fn first_run(&self) -> bool {
        self.chats.is_empty() && self.preferred_agent.is_none()
    }

    /// Whether the agents used are to be looked for.
    pub(crate) fn wants_used(&self) -> bool {
        matches!(self.default_agent, DefaultAgent::Recent(Recent::Unknown)) && self.first_run()
    }

    /// Takes the agents `used`, if they were looked for, and keeps the first
    /// that is `installed`. Whether it kept one, which is to be saved.
    pub(crate) fn settle_default(
        &mut self,
        used: Option<Vec<Agent>>,
        installed: &[String],
    ) -> bool {
        let first_run = self.first_run();
        let DefaultAgent::Recent(recent) = &mut self.default_agent else {
            return false;
        };
        // Two looks may run at once: the first to end tells.
        if let (Recent::Unknown, Some(used)) = (&*recent, used) {
            *recent = Recent::Used(used);
        }
        let Recent::Used(used) = &*recent else {
            return false;
        };
        let kept = used
            .iter()
            .find(|agent| installed.iter().any(|one| one == agent.wire_name()));
        let Some(&agent) = kept.filter(|_| first_run) else {
            return false;
        };
        *recent = Recent::Kept(agent);
        true
    }

    /// Whether the agent new chats start with may change as the first look
    /// for agents ends: a prompt sent now would go to the wrong one. However
    /// it was chosen, it may be gone since the last launch.
    pub(crate) fn deciding(&self) -> bool {
        self.setup.first_look()
    }

    /// The agent new chats start with here, one that is installed if any is.
    pub(crate) fn default_agent(&self) -> &str {
        let name = match &self.default_agent {
            // Gone since: as if it had not been found.
            DefaultAgent::Recent(Recent::Kept(agent))
                if !self.agents.is_empty()
                    && !self.agents.iter().any(|one| one == agent.wire_name()) =>
            {
                FALLBACK
            },
            chosen => chosen.name(),
        };
        missing::default(name, &self.agents)
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
