//! Where the chats are kept.

use {
    serde_json::Value,
    std::path::{Path, PathBuf},
};

/// The chats' records of `profile`: where the provider's `settings` say, or
/// else in the user's state. `None` without a home to have that in.
pub fn store_of(settings: &Value, profile: Option<&str>) -> Option<PathBuf> {
    if let Some(store) = settings.get("store").and_then(Value::as_str) {
        return Some(PathBuf::from(store));
    }
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(moonframe_providers::program::home()?.join(".local/state")))?;
    let name = profile.unwrap_or("default");
    Some(state.join("moonframe/chat").join(format!("{name}.json")))
}

/// The database of what was said in the chats of `store`, beside it.
pub fn history_of(store: &Path) -> PathBuf {
    store.with_extension("sqlite")
}
