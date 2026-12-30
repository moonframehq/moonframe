//! What was said, from the app's own history of chats, by its mark.

use {
    moonframe_replay::said::{self, Mark},
    std::{
        collections::HashMap,
        path::{Path, PathBuf},
    },
};

/// How a list of chats cuts its lines from messages.
pub(super) const CUT: said::Cut = said::Cut {
    last: moonframe_chat::said_line,
    reply: moonframe_chat::said_opening,
};

/// Texts by chat, then by mark.
#[derive(Default)]
pub(super) struct Texts(HashMap<String, HashMap<String, String>>);

/// Where the chats of `profile` are kept.
pub(super) fn history(profile: Option<&str>) -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state")))?;
    let name = profile.unwrap_or("default");
    Some(state.join("moonframe/chat").join(format!("{name}.sqlite")))
}

impl Texts {
    /// Reads the texts of the chats named, changing nothing.
    pub(super) fn read(path: &Path, chats: &[&str]) -> Result<Self, String> {
        let mut texts = Self::default();
        if chats.is_empty() {
            return Ok(texts);
        }
        for (chat, text) in moonframe_chat::said_in(path, chats)? {
            let marks = texts.0.entry(chat).or_default();
            marks.insert(said::mark(&text), text);
        }
        Ok(texts)
    }

    pub(super) fn find(&self, chat: &str, by: &Mark) -> Option<&str> {
        let texts = self.0.get(chat)?;
        let whole = by.whole.as_ref().and_then(|mark| texts.get(mark));
        let begins = || {
            let (count, start) = by.start.as_ref()?;
            texts
                .values()
                .find(|text| said::mark_start(text, *count).as_ref() == Some(start))
        };
        whole.or_else(begins).map(String::as_str)
    }
}
