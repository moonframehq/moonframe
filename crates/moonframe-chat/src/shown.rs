//! The chats that views show, which `app.chat` shares whole.
//!
//! An app can show several at once: each of its windows shows one, and a mod
//! can draw two side by side. A view only says that it shows a chat, not that
//! it stopped, so the last few are kept, and past those the ones a window says
//! it still has open.

use serde_json::Value;

/// The most chats shared whole, but for those open in a window.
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
        let ids = self.0.iter().filter(|id| there(id));
        ids.take(MOST).cloned().collect()
    }

    pub(crate) fn ids(&self) -> &[String] {
        &self.0
    }

    /// A view shows `chat` now; whether it was not the last one already. The
    /// oldest that is not `open` in a window makes room.
    pub(crate) fn show(&mut self, chat: &str, open: impl Fn(&str) -> bool) -> bool {
        self.put(0, chat, open)
    }

    /// As [`Self::show`], next to the last one shown, which stays the last.
    pub(crate) fn show_beside(&mut self, chat: &str, open: impl Fn(&str) -> bool) -> bool {
        self.put(1, chat, open)
    }

    fn put(&mut self, at: usize, chat: &str, open: impl Fn(&str) -> bool) -> bool {
        if self.rank(chat).is_some_and(|rank| rank <= at) {
            return false;
        }
        self.0.retain(|shown| shown != chat);
        let at = at.min(self.0.len());
        self.0.insert(at, chat.to_owned());
        while self.0.len() > MOST {
            let Some(oldest) = self.0.iter().rposition(|id| id != chat && !open(id)) else {
                break;
            };
            self.0.remove(oldest);
        }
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
            shown.show(&at.to_string(), |_| false);
        }
        // Shown again, the oldest outlives the next one.
        shown.show("0", |_| false);
        shown.show("new", |_| false);
        assert_eq!((shown.rank("new"), shown.rank("0")), (Some(0), Some(1)));
        assert_eq!(shown.rank("1"), None);
        assert_eq!(shown.0.len(), MOST);
    }

    #[test]
    fn those_beside_the_last_one_leave_it_the_last() {
        let mut shown = Shown::default();
        for id in ["c", "b", "a"] {
            shown.show(id, |_| false);
        }
        for id in ["b", "c", "d"] {
            assert!(shown.show_beside(id, |_| false) || id == "b");
        }
        assert_eq!(shown.ids(), ["a", "d", "c", "b"]);
        assert!(!shown.show_beside("a", |_| false));
        assert_eq!(shown.rank("a"), Some(0));
    }

    #[test]
    fn none_a_window_has_open_makes_room_for_another() {
        let open = |id: &str| id.starts_with("open");
        let mut shown = Shown::default();
        for id in ["open-1", "open-2", "open-3", "open-4", "open-5", "x", "y"] {
            shown.show(id, open);
        }
        let there = ["y", "open-5", "open-4", "open-3", "open-2", "open-1"];
        assert_eq!(shown.ids(), there);
        // The next launch keeps the last few.
        assert_eq!(shown.record(|_| true), serde_json::json!(there[..MOST]));
        // Closed there, they go as any does.
        shown.show("z", |_| false);
        assert_eq!(shown.ids(), ["z", "y", "open-5", "open-4"]);
    }

    #[test]
    fn the_next_launch_has_those_still_there() {
        let mut shown = Shown::default();
        for id in ["closed", "first", "last"] {
            assert!(shown.show(id, |_| false));
            assert!(!shown.show(id, |_| false), "it shows already");
        }
        let saved = shown.record(|id| id != "closed");
        assert_eq!(Shown::restore(&saved).ids(), ["last", "first"]);
        assert!(Shown::restore(&Value::Null).ids().is_empty());
    }
}
