//! What was said, from the app's own history of chats, by its mark.

use {
    moonframe_chat::Message,
    moonframe_replay::said::{self, By, Hash, Mark, Part},
    std::{
        collections::{BTreeSet, HashMap},
        path::{Path, PathBuf},
    },
};

/// How a list of chats cuts its lines from messages.
pub(super) const CUT: said::Cut = said::Cut {
    last: moonframe_chat::said_line,
    reply: moonframe_chat::said_opening,
};

/// The messages of some chats, each by its chat, and whole ones by who said
/// them and their mark.
#[derive(Default)]
pub(super) struct Texts(HashMap<String, HashMap<(By, Hash), String>>);

/// Where the chats of `profile` are kept.
pub(super) fn history(profile: Option<&str>) -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state")))?;
    let name = profile.unwrap_or("default");
    Some(state.join("moonframe/chat").join(format!("{name}.sqlite")))
}

impl Texts {
    /// Reads the texts of the chats named, changing nothing. Without a history
    /// there are none: every message is gone from it.
    pub(super) fn read(path: &Path, chats: &BTreeSet<&str>) -> Result<Self, String> {
        if chats.is_empty() || !path.exists() {
            return Ok(Self::default());
        }
        moonframe_chat::said_in(path, chats).map(Self::of)
    }

    fn of(messages: Vec<Message>) -> Self {
        let mut texts = Self::default();
        for message in messages {
            let by = match message.user {
                true => By::User,
                false => By::Agent,
            };
            let chat = texts.0.entry(message.chat).or_default();
            chat.insert((by, Hash::of(&message.text)), message.text);
        }
        texts
    }
}

impl said::Texts for Texts {
    fn find(&self, chat: &str, by: By, mark: &Mark) -> Option<&str> {
        let texts = self.0.get(chat)?;
        let found = match mark.part {
            Part::Whole => texts.get(&(by, mark.hash)),
            Part::Coming | Part::Head | Part::Tail => (texts.iter())
                .find(|((who, _), text)| *who == by && mark.is_of(text))
                .map(|(_, text)| text),
        };
        found.map(String::as_str)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_never_had_a_chat_has_no_history_to_read() {
        let folder = tempfile::tempdir().unwrap();
        let chats = BTreeSet::from(["a"]);
        let texts = Texts::read(&folder.path().join("none.sqlite"), &chats).unwrap();
        assert!(texts.0.is_empty());
    }
}
