//! `[settings] keep`: how many chats are remembered before the oldest ended
//! ones are dropped, and the favorites, which never are.
use {
    super::{Chat, Phase, Shared, State, lock, recording},
    serde_json::{Value, json},
};

/// Chats kept when `keep` is not set.
pub(super) const DEFAULT: usize = 24;
/// The most `keep` may ask for: every chat is shared at each publish.
pub(super) const MOST: usize = 200;

/// What `settings` ask for, if anything.
pub(super) fn from_settings(settings: &Value) -> Option<usize> {
    let keep = settings.get("keep")?.as_u64()?;
    Some(usize::try_from(keep).map_or(MOST, |keep| keep.clamp(1, MOST)))
}

/// Drops the oldest ended chats past `keep`, but no favorite.
pub(super) fn trim(state: &mut State, scripted: bool, keep: Option<usize>) {
    let keep = keep.unwrap_or(DEFAULT);
    let same_kind = |chat: &Chat| (chat.agent == recording::AGENT) == scripted;
    while state.chats.iter().filter(|chat| same_kind(chat)).count() > keep {
        let Some(at) = state.chats.iter().rposition(|chat| {
            same_kind(chat)
                && !chat.favorite
                && matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_))
        }) else {
            break;
        };
        state.chats.remove(at);
    }
}

/// `{ favorite = chat, on = bool }` from the chat's `owner`.
pub(super) fn favorite(
    shared: &Shared,
    owner: &str,
    message: &Value,
) -> Result<Option<Value>, String> {
    let id = message.get("favorite").and_then(Value::as_str);
    let on = message
        .get("on")
        .and_then(Value::as_bool)
        .ok_or_else(|| "`on` is true or false".to_owned())?;
    let mut state = lock(shared);
    let chat = id
        .and_then(|id| state.chat_mut(id))
        .filter(|chat| chat.owner == owner)
        .ok_or_else(|| "no such chat".to_owned())?;
    chat.favorite = on;
    state.unsaved = true;
    Ok(Some(json!({ "chat": id })))
}
