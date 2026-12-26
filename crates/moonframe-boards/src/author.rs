//! Who an agent's change is by. A chat's agent and the sub-agents it starts
//! ask with one pass, and may use the same boards, but each is an author of
//! its own: none writes over what another did unseen, or takes it back.

use moonframe_providers::mcp::caller::{Caller, caller};

/// Parts a chat from the agent in it. No app, profile or window has it.
const PART: char = '~';
/// How much of the id of the call that started a sub-agent names it: its end,
/// as ids of one agent begin alike.
const SHORT: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Author {
    chat: String,
    by: String,
    known: bool,
}

impl Author {
    /// Who made `call` in `chat`, which writes `window`. It may wait for the
    /// chat to hear of the call.
    pub(crate) fn of(chat: String, window: &str, call: Option<&str>) -> Self {
        // Not every agent says which call it is: all of such a chat are one.
        let Some(call) = call else {
            return Self::own(chat);
        };
        match caller(window, call) {
            Some(Caller::Chat) => Self::own(chat),
            Some(Caller::Helper(started)) => Self {
                by: part(&chat, &started),
                chat,
                known: true,
            },
            // A chat lists only the first calls of a sub-agent. One it does
            // not know is by nobody else, so it writes over nothing unseen.
            None => Self {
                by: part(&chat, call),
                chat,
                known: false,
            },
        }
    }

    fn own(chat: String) -> Self {
        Self {
            by: chat.clone(),
            chat,
            known: true,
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

fn part(chat: &str, call: &str) -> String {
    let letters: Vec<char> = call.chars().filter(char::is_ascii_alphanumeric).collect();
    let end: String = letters[letters.len().saturating_sub(SHORT)..]
        .iter()
        .collect();
    format!("{chat}{PART}{end}")
}
