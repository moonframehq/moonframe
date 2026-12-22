//! The room of one publish: a provider may share so many values
//! (`MAX_ENTRIES`), and one over is refused whole, so the chats of an app
//! that keeps many share less of themselves rather than none of them.

use {
    crate::{Chat, Phase, project},
    moonframe_chat_view::Limits,
    moonframe_providers::MAX_ENTRIES,
    serde_json::Value,
};

/// A chat with no room for its rows: how it stands, its title, its last
/// line and one question it asks.
const LINE: Limits = Limits {
    rows: 0,
    plan: 0,
    queue: 0,
    permissions: 1,
    ..Limits::SHORT
};

/// `chats` as `app.chat.chats` shares them, in what `rest`, the other values
/// of the publish, leaves. The chat in `focus` is served first, then those
/// attached, then the others, each newest first. Once one had to share less,
/// those after it do too, so none is prepared over and over.
pub(crate) fn share(
    chats: &[Chat],
    focus: Option<&str>,
    raw: bool,
    now_ms: u64,
    rest: &Value,
) -> Vec<Value> {
    let mut shared: Vec<Value> = chats.iter().map(project::record).collect();
    let taken = values(rest) + shared.iter().map(values).sum::<usize>();
    let mut left = MAX_ENTRIES.saturating_sub(taken);
    let mut order: Vec<usize> = (0..chats.len()).collect();
    order.sort_by_key(|at| {
        let chat = &chats[*at];
        (focus != Some(&chat.id), chat.phase != Phase::Live)
    });
    // From all of a chat to a line of it, with how many raw entries.
    let levels = [
        (Limits::FULL, project::FULL_ENTRIES),
        (Limits::SHORT, project::SHORT_ENTRIES),
        (LINE, 0),
    ];
    let mut others = 1;
    for at in order {
        let chat = &chats[at];
        let in_focus = focus == Some(&chat.id);
        let first = if in_focus {
            0
        } else {
            others
        };
        for (level, (limits, entries)) in levels.iter().enumerate().skip(first) {
            let fields = project::shown(chat, limits, raw.then_some(*entries), now_ms);
            let size = fields.iter().map(|(_, value)| values(value)).sum();
            if let Some(rest) = left.checked_sub(size) {
                left = rest;
                for (key, value) in fields {
                    shared[at][key] = value;
                }
                break;
            }
            if !in_focus {
                others = level + 1;
            }
        }
    }
    shared
}

/// The values `value` counts for in a publish, itself included.
fn values(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(values).sum(),
        Value::Object(fields) => fields.values().map(values).sum(),
        _ => 0,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub(crate) mod tests;
