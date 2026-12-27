//! The pass grants access to a chat. Attribution within it prevents accidental
//! conflicts between cooperating agents. The agent process reports both call
//! IDs and parentage, so it cannot authenticate one helper against another.

use {
    crate::mcp::fresh,
    moonframe_providers::mcp::{
        caller::{Caller, caller},
        pass::pass,
    },
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Author {
    chat: String,
    pub(crate) generation: i64,
    by: String,
    known: bool,
    pub(crate) role: Option<Caller>,
}

impl Author {
    /// Who made `call` in `chat`, which writes `window`. It may wait for the
    /// chat to hear of the call.
    pub(crate) fn of(chat: String, generation: i64, window: &str, call: Option<&str>) -> Self {
        // Clients without call IDs keep their existing shared author. Omitting
        // an ID cannot select the main agent of a client that reports IDs.
        let Some(call) = call else {
            return Self {
                by: chat.clone(),
                chat,
                generation,
                known: true,
                role: None,
            };
        };
        let role = caller(window, call);
        let (by, known) = match &role {
            Some(Caller::Chat) => (format!("{chat}~main-agent"), true),
            Some(Caller::Helper(started)) => {
                // Use the full parent ID without exposing it as a reusable call ID.
                let id = pass("board-helper", started);
                (format!("{chat}~helper-{id}"), true)
            },
            // Never let an unrecognized call choose or repeat an author.
            None => (format!("{chat}~unknown-{}", fresh()), false),
        };
        Self {
            chat,
            by,
            generation,
            known,
            role,
        }
    }

    /// The chat, which is what may use a board.
    pub(crate) fn chat(&self) -> &str {
        &self.chat
    }

    /// Its name on a board.
    pub(crate) fn by(&self) -> &str {
        &self.by
    }

    /// Whether its next call will be by the same.
    pub(crate) fn known(&self) -> bool {
        self.known
    }
}
