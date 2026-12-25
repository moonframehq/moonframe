//! How the user gets to a new chat from any other app, the same for every
//! window of the app and at every launch: `{ menu_bar = bool }`, the app's item
//! in the menu bar, and `{ new_chat_keys = "ctrl-alt-space" }`, a system-wide
//! shortcut, or `false` for none. They are shared as `app.chat.menu_bar` and
//! `app.chat.new_chat_keys`. The app's own mods ask the system for them
//! (`app:status-item`, `app:hotkey`).
use {
    super::{Shared, lock},
    moonframe_core::Chord,
    serde_json::{Value, json},
};

/// What a message may change.
pub(crate) const ACTIONS: &[&str] = &["menu_bar", "new_chat_keys"];

#[derive(Default)]
pub(crate) struct Quick {
    pub(crate) menu_bar: bool,
    pub(crate) keys: Option<String>,
}

/// A shortcut the system can be asked for.
fn chord(keys: &str) -> Result<String, String> {
    let chord = Chord::parse(keys)?;
    if !chord.on_mac_keyboard() {
        return Err(format!(
            "`{}` can't be in a shortcut every app hears: use a letter, a digit or a function \
             key up to f20",
            chord.key
        ));
    }
    if chord.for_every_app() {
        return Ok(keys.to_owned());
    }
    Err(format!(
        "`{keys}` is one other apps need: use two of ctrl, alt, shift and cmd with a key, or a \
         function key"
    ))
}

impl Quick {
    /// The record [`Self::restore`] reads.
    pub(crate) fn record(&self) -> Value {
        json!({ "menu_bar": self.menu_bar, "keys": self.keys })
    }

    pub(crate) fn restore(record: &Value) -> Self {
        Self {
            menu_bar: record["menu_bar"] == true,
            keys: record["keys"].as_str().and_then(|keys| chord(keys).ok()),
        }
    }

    fn set(&mut self, action: &str, value: &Value) -> Result<(), String> {
        match (action, value) {
            ("menu_bar", Value::Bool(on)) => self.menu_bar = *on,
            ("menu_bar", _) => return Err("`menu_bar` is true or false".to_owned()),
            (_, Value::Bool(false)) => self.keys = None,
            (_, Value::String(keys)) => self.keys = Some(chord(keys)?),
            _ => return Err("`new_chat_keys` is a shortcut, or false".to_owned()),
        }
        Ok(())
    }
}

/// One of [`ACTIONS`].
pub(crate) fn handle(
    shared: &Shared,
    action: &str,
    message: &Value,
) -> Result<Option<Value>, String> {
    let mut state = lock(shared);
    state.quick.set(action, &message[action])?;
    state.unsaved = true;
    state.dirty = true;
    Ok(Some(json!({})))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_every_app_uses_is_refused_and_the_last_one_stays() {
        let mut quick = Quick::default();
        quick
            .set("new_chat_keys", &json!("ctrl-alt-space"))
            .unwrap();
        for wrong in [
            json!("cmd-c"),
            json!("a"),
            json!("hyper-x"),
            // No Mac keyboard has these, so the system could not take them.
            json!("f21"),
            json!("ctrl-alt-?"),
            json!("ctrl-alt-é"),
            json!(true),
            Value::Null,
        ] {
            assert!(quick.set("new_chat_keys", &wrong).is_err(), "{wrong}");
        }
        assert_eq!(quick.keys.as_deref(), Some("ctrl-alt-space"));
        let again = Quick::restore(&quick.record());
        assert_eq!(again.record(), quick.record());
        quick.set("new_chat_keys", &json!(false)).unwrap();
        assert_eq!(quick.keys, None);
    }
}
