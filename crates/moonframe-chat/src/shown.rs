//! The chats that views show, which `app.chat` shares whole.
//!
//! An app can show several at once: each of its windows shows one, and a mod
//! can draw two side by side. A view only says that it shows a chat, not that
//! it stopped, so the last few are kept.

/// The most chats shared whole.
const MOST: usize = 4;

#[derive(Default)]
pub(crate) struct Shown(Vec<String>);

impl Shown {
    /// A view shows `chat` now.
    pub(crate) fn show(&mut self, chat: &str) {
        self.0.retain(|shown| shown != chat);
        self.0.insert(0, chat.to_owned());
        self.0.truncate(MOST);
    }

    /// Where `chat` is among the chats shown, 0 for the last one.
    pub(crate) fn rank(&self, chat: &str) -> Option<usize> {
        self.0.iter().position(|shown| shown == chat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chats_shown_last_are_kept_each_once() {
        let mut shown = Shown::default();
        for at in 0..MOST {
            shown.show(&at.to_string());
        }
        // Shown again, the oldest outlives the next one.
        shown.show("0");
        shown.show("new");
        assert_eq!((shown.rank("new"), shown.rank("0")), (Some(0), Some(1)));
        assert_eq!(shown.rank("1"), None);
        assert_eq!(shown.0.len(), MOST);
    }
}
