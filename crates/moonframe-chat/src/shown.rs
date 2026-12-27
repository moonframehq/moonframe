//! The chats that views show, which `app.chat` shares whole.
//!
//! An app can show several at once: each of its windows shows one, and a mod
//! can draw two side by side. A view only says that it shows a chat, not that
//! it stopped, so the last few are kept.

use serde_json::Value;

/// The most chats shared whole.
const MOST: usize = 4;

#[derive(Default)]
pub(crate) struct Shown(Vec<String>);

impl Shown {
    /// Those of the last launch, which the next one opens on.
    pub(crate) fn restore(saved: &Value) -> Self {
        let ids = saved.as_array().into_iter().flatten();
        let ids = ids.filter_map(Value::as_str).take(MOST);
        Self(ids.map(str::to_owned).collect())
    }

    /// Those `there`, for the next launch.
    pub(crate) fn record(&self, there: impl Fn(&str) -> bool) -> Value {
        self.0.iter().filter(|id| there(id)).cloned().collect()
    }

    pub(crate) fn ids(&self) -> &[String] {
        &self.0
    }

    /// A view shows `chat` now; whether it was not the last one already.
    pub(crate) fn show(&mut self, chat: &str) -> bool {
        if self.rank(chat) == Some(0) {
            return false;
        }
        self.0.retain(|shown| shown != chat);
        self.0.insert(0, chat.to_owned());
        self.0.truncate(MOST);
        true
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

    #[test]
    fn the_next_launch_has_those_still_there() {
        let mut shown = Shown::default();
        for id in ["closed", "first", "last"] {
            assert!(shown.show(id));
            assert!(!shown.show(id), "it shows already");
        }
        let saved = shown.record(|id| id != "closed");
        assert_eq!(Shown::restore(&saved).ids(), ["last", "first"]);
        assert!(Shown::restore(&Value::Null).ids().is_empty());
    }
}
