//! `[settings] keep`: how many chats are remembered before the oldest ended
//! ones are dropped.
use {
    super::{Chat, Phase, State, recording},
    serde_json::Value,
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

/// Drops the oldest ended chats past `keep`.
pub(super) fn trim(state: &mut State, scripted: bool, keep: Option<usize>) {
    let keep = keep.unwrap_or(DEFAULT);
    let same_kind = |chat: &Chat| (chat.agent == recording::AGENT) == scripted;
    while state.chats.iter().filter(|chat| same_kind(chat)).count() > keep {
        let Some(at) = state.chats.iter().rposition(|chat| {
            same_kind(chat) && matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_))
        }) else {
            break;
        };
        state.chats.remove(at);
    }
}
