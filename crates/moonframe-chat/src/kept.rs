//! Chats that are never deleted for being old, because a plugin the user
//! allowed (`chats.keep`) asked, under its name. The shell passes both on:
//!
//! - `{ keep_chat = id, on = bool, by = name }`: keeps one, or lets it go. The
//!   answer has `gone = true` when there is no such chat: deleted, perhaps
//!   while the plugin was off.
//! - `{ keep_only = { names } }`: the plugins that may still keep chats. What
//!   any other kept goes when it is old, as any chat.
//!
//! The user deletes one as any other.
use {
    super::{Shared, history::Ask, lock},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::collections::{BTreeMap, BTreeSet},
};

/// The most one plugin keeps: they may be what stops a disk from filling.
const MOST: usize = 100;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Kept {
    /// The chats, by the plugin's name.
    by: BTreeMap<String, BTreeSet<String>>,
}

impl Kept {
    pub(crate) fn record(&self) -> Value {
        json!(self.by)
    }

    pub(crate) fn restore(record: &Value) -> Self {
        Self {
            by: serde_json::from_value(record.clone()).unwrap_or_default(),
        }
    }

    pub(crate) fn has(&self, chat: &str) -> bool {
        self.chats().any(|kept| kept == chat)
    }

    pub(crate) fn chats(&self) -> impl Iterator<Item = &str> {
        self.by.values().flatten().map(String::as_str)
    }

    /// The chat is deleted.
    pub(crate) fn forget(&mut self, chat: &str) {
        self.by.retain(|_, chats| {
            chats.remove(chat);
            !chats.is_empty()
        });
    }

    fn put(&mut self, chat: &str, by: &str, on: bool) -> Result<(), String> {
        if by.is_empty() || chat.is_empty() {
            return Err("name a chat and who keeps it".to_owned());
        }
        let chats = self.by.entry(by.to_owned()).or_default();
        if on && chats.len() >= MOST && !chats.contains(chat) {
            return Err(format!("{by} keeps {MOST} chats already"));
        }
        if on {
            chats.insert(chat.to_owned());
        } else {
            chats.remove(chat);
        }
        self.by.retain(|_, chats| !chats.is_empty());
        Ok(())
    }
}

/// `keep_chat` or `keep_only`.
pub(crate) fn handle(
    shared: &Shared,
    host: &Handle,
    sender: (&str, &str),
    action: &str,
    message: &Value,
) -> Result<Option<Value>, String> {
    let text = |key: &str| message.get(key).and_then(Value::as_str).unwrap_or_default();
    let mut state = lock(shared);
    if action == "keep_only" {
        // An empty Luau table is a map: nobody may.
        let names = message["keep_only"].as_array().into_iter().flatten();
        let names: BTreeSet<&str> = names.filter_map(Value::as_str).collect();
        let before = state.kept.by.len();
        state.kept.by.retain(|by, _| names.contains(by.as_str()));
        state.unsaved |= state.kept.by.len() != before;
        return Ok(Some(json!({})));
    }
    let on = message.get("on").and_then(Value::as_bool);
    let on = on.ok_or("`on` is true or false")?;
    let chat = text("keep_chat");
    state.kept.put(chat, text("by"), on)?;
    state.unsaved = true;
    // Without the history there should be, nobody knows that it is gone.
    if !on || state.chat(chat).is_some() || state.history.is_missing() {
        return Ok(Some(json!({ "chat": chat })));
    }
    if state.history.on() {
        // Only its thread knows the chats that are not loaded.
        let ask = Ask::of(host, sender, "keep_chat", message);
        state.history.ask(ask);
        return Ok(None);
    }
    state.kept.forget(chat);
    Ok(Some(json!({ "chat": chat, "gone": true })))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_stays_while_one_keeps_it() {
        let mut kept = Kept::default();
        kept.put("a", "crew", true).unwrap();
        kept.put("a", "notes", true).unwrap();
        kept.put("a", "crew", false).unwrap();
        assert!(kept.has("a"));
        assert_eq!(Kept::restore(&kept.record()), kept);
        assert_eq!(Kept::restore(&Value::Null), Kept::default());
        kept.forget("a");
        assert!(!kept.has("a") && kept.by.is_empty());
        for n in 0..MOST {
            kept.put(&n.to_string(), "crew", true).unwrap();
        }
        assert!(kept.put("one more", "crew", true).is_err());
        assert!(kept.put("7", "crew", true).is_ok());
        assert!(kept.put("one more", "notes", true).is_ok());
        assert!(kept.put("a", "", true).is_err());
    }
}
