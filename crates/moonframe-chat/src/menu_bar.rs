//! Whether the user wants the app's item in the menu bar: `{ menu_bar = bool }`
//! says so, for every window of the app and every launch, and
//! `app.chat.menu_bar` is what was last said, false until then. The app's own
//! mods draw the item (`app:status-item`).
use {
    super::{Shared, lock},
    serde_json::{Value, json},
};

/// `menu_bar`.
pub(crate) fn handle(shared: &Shared, message: &Value) -> Result<Option<Value>, String> {
    let on = message.get("menu_bar").and_then(Value::as_bool);
    let on = on.ok_or("`menu_bar` is true or false")?;
    let mut state = lock(shared);
    state.menu_bar = on;
    state.unsaved = true;
    state.dirty = true;
    Ok(Some(json!({})))
}
