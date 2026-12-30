//! Which entries a guest may see around scheduled deliveries.

use {
    herdr_chat_protocol::{EntryKind, Transcript},
    moonframe_chat_view::{auto, scheduled},
};

#[derive(Clone, Copy)]
pub(crate) enum Privacy {
    Public,
    /// A delivery's turn, or one whose start was cut from history.
    Running,
    /// That turn is over, but the agent can still reply to it on its own,
    /// when a background task wakes it. Only a new prompt ends this.
    Ended,
}

impl Privacy {
    pub(crate) fn at_click(chat: &Transcript) -> Self {
        let mut privacy = if chat.truncated {
            Self::Running
        } else {
            Self::Public
        };
        for entry in &chat.entries {
            privacy.shows(&entry.kind);
        }
        // With no turn running, a missing boundary is not coming: the chat
        // program stopped mid-turn, or replayed history without one. A prompt
        // with nothing after it may be a turn that has yet to say it started.
        let unanswered = chat
            .entries
            .last()
            .is_some_and(|entry| matches!(entry.kind, EntryKind::User { .. }));
        if matches!(privacy, Self::Running) && chat.turn.is_none() && !unanswered {
            return Self::Ended;
        }
        privacy
    }

    /// Takes the next entry in order; true when a guest may see it.
    pub(crate) fn shows(&mut self, entry: &EntryKind) -> bool {
        match entry {
            EntryKind::User { text, .. } if scheduled::is_delivery(text) => *self = Self::Running,
            // Auto follows up on what came before, so it is not a new subject.
            // A prompt steered into a running turn is part of that turn.
            EntryKind::User { text, .. }
                if matches!(self, Self::Ended)
                    && auto::told(text).0 != Some(auto::Sender::Auto) =>
            {
                *self = Self::Public;
            },
            EntryKind::Turn(_) if matches!(self, Self::Running) => *self = Self::Ended,
            _ => {},
        }
        matches!(self, Self::Public)
    }
}
