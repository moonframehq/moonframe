//! `[settings] keep`: how many chats are remembered before the oldest ended
//! ones are dropped, and the favorites, which never are. With a `history` it
//! says only how many are loaded.
use {
    super::{Chat, Phase, Shared, State, lock, recording},
    serde_json::{Value, json},
};

/// What a page of settings may change, without driving chats.
pub(crate) const SETTINGS: &[&str] = &[
    // keep-sorted start
    "hide_examples",
    "interface",
    "keep_chats",
    "mend_windows",
    "menu_bar",
    "new_chat_keys",
    // keep-sorted end
];

/// Chats kept when `keep` is not set.
pub(super) const DEFAULT: usize = 24;
/// The most `keep` may ask for, and the most favorites beside those: every
/// chat is shared at each publish, which holds only so many values.
pub(super) const MOST: usize = 200;

/// What `settings` ask for, if anything.
pub(super) fn from_settings(settings: &Value) -> Option<usize> {
    let keep = settings.get("keep")?.as_u64()?;
    Some(usize::try_from(keep).map_or(MOST, |keep| keep.clamp(1, MOST)))
}

/// Drops the oldest ended chats past `keep`. Favorites neither go nor count,
/// so many of them leave the others their room.
pub(super) fn trim(state: &mut State, scripted: bool, keep: Option<usize>) {
    let keep = keep.unwrap_or(DEFAULT);
    if !scripted && state.history.on() {
        unload(state, keep);
        return;
    }
    let counts = |chat: &Chat| !chat.favorite && (chat.agent == recording::AGENT) == scripted;
    while state.chats.iter().filter(|chat| counts(chat)).count() > keep {
        let Some(at) = state.chats.iter().rposition(|chat| {
            counts(chat) && matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_))
        }) else {
            break;
        };
        state.chats.remove(at);
    }
}

/// With a history, nothing is lost by leaving memory, so the oldest ended
/// chats past `keep` do, favorites too, but none that a window shows or that
/// was just loaded for a prompt.
fn unload(state: &mut State, keep: usize) {
    let mut over = state.chats.len().saturating_sub(keep);
    if !state.history.holds() {
        return;
    }
    for at in (0..state.chats.len()).rev() {
        if over == 0 {
            break;
        }
        let chat = &state.chats[at];
        let shown = state.shown.rank(&chat.id).is_some() || state.history.is_open(&chat.id);
        let awaited = state.history.loaded.iter().any(|(id, _)| *id == chat.id);
        if !shown
            && !awaited
            && chat.agent != recording::AGENT
            && matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_))
        {
            state.chats.remove(at);
            over -= 1;
        }
    }
}

/// `{ favorite = chat, on = bool }` from the chat's `owner`; one more than
/// [`MOST`] is refused.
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
    let bounded = !state.history.on();
    let marked = state.chats.iter().filter(|chat| chat.favorite).count();
    let chat = id
        .and_then(|id| state.chat_mut(id))
        .filter(|chat| chat.owner == owner)
        .ok_or_else(|| "no such chat".to_owned())?;
    if bounded && on && !chat.favorite && marked >= MOST {
        return Err(format!(
            "There are already {MOST} favorites. Remove one to add another."
        ));
    }
    chat.favorite = on;
    state.unsaved = true;
    Ok(Some(json!({ "chat": id })))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
