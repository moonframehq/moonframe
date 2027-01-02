//! Which prompt brought a chat from a messaging service the app's own brief
//! (`Chat::unbriefed`). One the user takes back while it waits, or that is
//! refused, brought nothing: the next one is to.

use {
    crate::State,
    herdr_chat_protocol::{Command, CommandId},
    std::collections::HashMap,
};

struct Sent {
    prompt: CommandId,
    /// The command that takes it back, until it is answered.
    back: Option<CommandId>,
}

/// By chat, the prompt that brought its brief.
#[derive(Default)]
pub(crate) struct Briefings(HashMap<String, Sent>);

impl Briefings {
    pub(crate) fn sent(&mut self, chat: &str, prompt: CommandId) {
        let sent = Sent { prompt, back: None };
        self.0.insert(chat.to_owned(), sent);
    }

    /// `id` takes the prompt `prompt` back.
    pub(crate) fn takes_back(&mut self, chat: &str, prompt: CommandId, id: CommandId) {
        if let Some(sent) = self.0.get_mut(chat).filter(|sent| sent.prompt == prompt) {
            sent.back = Some(id);
        }
    }
}

impl State {
    /// The command `id` of `chat` was done, or refused.
    pub(crate) fn briefing_answered(&mut self, chat: &str, id: CommandId, done: bool) {
        let Some(sent) = self.briefings.0.get(chat) else {
            return;
        };
        let lost = if done {
            sent.back == Some(id)
        } else {
            sent.prompt == id
        };
        if !lost {
            return;
        }
        self.briefings.0.remove(chat);
        if let Some(chat) = self.chat_mut(chat) {
            chat.unbriefed = true;
            self.unsaved = true;
            self.dirty = true;
        }
    }
}

/// The queued prompt `command` takes back.
pub(crate) fn taken_back(command: &Command) -> Option<CommandId> {
    match command {
        Command::Unqueue { id } => Some(*id),
        _ => None,
    }
}
