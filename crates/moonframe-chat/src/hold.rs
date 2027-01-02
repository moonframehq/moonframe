//! What waits for a chat before it goes to the chat's program: all while it
//! starts, and what starts a turn until the window the last one left is kept
//! as a version (see `versions`), as the agent would change its files while
//! they are read. One that starts again to get tools (see `remote::tools`)
//! takes nothing until then.
use {
    super::{
        Chat, Chats, State, lock,
        models::pin::{self, Route},
    },
    herdr_chat_protocol::Command,
};

/// Commands a chat holds.
pub(super) const MAX_HELD: usize = 8;

/// Whether `command` waits for the window of chat `id` to be kept, or for its
/// program to be started again.
pub(super) fn waits(state: &State, id: &str, command: &Command) -> bool {
    let turns = matches!(command, Command::Prompt { .. } | Command::SendNow { .. });
    state.chat(id).is_some_and(|chat| {
        chat.restarts() || (turns && (chat.pinned() || state.versions.waits(chat)))
    })
}

/// Whether a prompt sent to `chat` now would be held, for whatever reason.
pub(super) fn holds(state: &State, chat: &Chat) -> bool {
    chat.writer.is_none()
        || chat.waiting() > 0
        || chat.restarts()
        || chat.pinned()
        || state.versions.waits(chat)
}

impl Chat {
    /// Holds what [`Self::held`] has room for, in the order it came.
    pub(super) fn hold(&mut self, id: herdr_chat_protocol::CommandId, command: Command) -> bool {
        let room = self.waiting() < MAX_HELD;
        if room {
            self.held.push((id, command));
        }
        room
    }

    /// How many commands wait, for whatever reason.
    pub(super) fn waiting(&self) -> usize {
        self.held.len() + self.uploading().count()
    }

    /// Forgets all that waits: its program is gone.
    pub(super) fn drop_waiting(&mut self) {
        self.held.clear();
        self.drop_uploads();
    }
}

impl Chats {
    /// Sends what was held for a window that is kept now.
    pub(super) fn send_held(&self, host: &moonframe_providers::Handle) {
        let mut refused = Vec::new();
        let mut state = lock(&self.state);
        let suggests = state.suggests;
        let State {
            chats, versions, ..
        } = &mut *state;
        for chat in chats.iter_mut().filter(|chat| {
            !chat.held.is_empty() || (chat.pinned() && chat.uploading().next().is_some())
        }) {
            if chat.restarts() || versions.waits(chat) || chat.writer.is_none() {
                continue;
            }
            match chat.startup_route() {
                Route::Starting => continue,
                Route::Changed => {
                    chat.reject_start(&mut refused);
                    continue;
                },
                Route::Ready => {},
            }
            // Keep the pin during file transfer. A reconnect or options
            // change must be checked again before writing the actual prompt.
            if chat.pinned()
                && chat
                    .held
                    .iter()
                    .any(|(_, cmd)| matches!(cmd, Command::Prompt { .. }))
            {
                chat.settings = None;
            }
            let Some(writer) = chat.writer.as_mut() else {
                continue;
            };
            for (id, command) in std::mem::take(&mut chat.held) {
                // A connection that dropped answers each of them as it ends.
                if !crate::link::command(writer, id, command, suggests) {
                    break;
                }
            }
        }
        for id in refused {
            state.refuse(host, id, pin::CHANGED);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::{auto::tests::windowed, commands::typed},
        herdr_chat_protocol::{ClientMessage, read_frame},
        serde_json::json,
    };

    #[test]
    fn what_starts_a_turn_waits_for_the_window_and_goes_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let (chats, host, mut server) = windowed(dir.path());
        let send = |command, action| {
            chats
                .command("shell", "c1", command, json!("p"), action)
                .unwrap();
        };
        let held = || lock(&chats.state).chats[0].held.len();
        let mut taken = || {
            let Some(ClientMessage::Command { command, .. }) = read_frame(&mut server).unwrap()
            else {
                panic!("a command")
            };
            command
        };
        // The turn ended and its window is not looked at yet. What starts no
        // turn goes at once.
        send(Command::SetAutoAccept { on: true }, "auto_accept");
        assert!(matches!(taken(), Command::SetAutoAccept { on: true }));
        send(typed("Make it a calendar".to_owned(), Vec::new()), "prompt");
        // Nor does what follows it overtake it.
        send(Command::Cancel, "cancel");
        chats.send_held(&host);
        assert_eq!(held(), 2);
        crate::versions::watch(&chats.state, &host);
        chats.send_held(&host);
        assert_eq!(held(), 0);
        assert!(matches!(taken(), Command::Prompt { text, .. } if text == "Make it a calendar"));
        assert!(matches!(taken(), Command::Cancel));
        // Kept, so the next goes at once.
        send(typed("And red".to_owned(), Vec::new()), "prompt");
        assert!(matches!(taken(), Command::Prompt { text, .. } if text == "And red"));
    }
}
