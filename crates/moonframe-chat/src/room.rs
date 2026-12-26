//! The room of one publish: a provider may share so many values
//! (`MAX_ENTRIES`), and one over is refused whole, so the chats of an app
//! that keeps many share less of themselves rather than none of them.

use {
    crate::{Chat, Phase, project, shown::Shown},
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

/// What a chat shares beside its record, and the values that counts for.
#[derive(Default)]
struct Part {
    fields: Vec<(&'static str, Value)>,
    size: usize,
}

/// `chats` as `app.chat.chats` shares them, in what `rest`, the other values
/// of the publish, leaves: those in `shown` whole and the others' last rows
/// where all fit. Where they don't, the one shown last is served first, then
/// each other gets a [`LINE`], and what is left goes to the others shown, whole
/// or else their last rows, then to the rest's rows: those attached first,
/// then the others, each newest first.
#[cfg(test)]
pub(crate) fn share(
    chats: &[Chat],
    shown: &Shown,
    raw: bool,
    now_ms: u64,
    rest: &Value,
) -> Vec<Value> {
    share_with_reserved(chats, shown, raw, now_ms, rest, 0)
}

pub(crate) fn share_with_reserved(
    chats: &[Chat],
    shown: &Shown,
    raw: bool,
    now_ms: u64,
    rest: &Value,
    reserved: usize,
) -> Vec<Value> {
    let mut shared: Vec<Value> = chats.iter().map(project::record).collect();
    let taken = values(rest) + reserved + shared.iter().map(values).sum::<usize>();
    let mut left = MAX_ENTRIES.saturating_sub(taken);
    let part = |at: usize, limits: &Limits, entries: Option<usize>| {
        let mut fields = project::shown(&chats[at], limits, entries.filter(|_| raw), now_ms);
        // A header reads these. A window may still show a chat no longer
        // among those shown last, while it runs. In the ended ones off
        // screen, of which an app keeps many, rows need the room more.
        if shown.rank(&chats[at].id).is_none()
            && chats[at].phase != Phase::Live
            && let Some((_, Value::Object(view))) =
                fields.iter_mut().find(|(key, _)| *key == "view")
        {
            view.remove("answered");
            view.remove("ended");
        }
        let size = fields.iter().map(|(_, value)| values(value)).sum();
        Part { fields, size }
    };
    let whole = |at| part(at, &Limits::FULL, Some(project::FULL_ENTRIES));
    let short = |at| part(at, &Limits::SHORT, Some(project::SHORT_ENTRIES));
    let line = |at| part(at, &LINE, None);
    let rank = |at: usize| shown.rank(&chats[at].id);

    let mut best: Vec<Part> = (0..chats.len())
        .map(|at| {
            if rank(at).is_some() {
                whole(at)
            } else {
                short(at)
            }
        })
        .collect();
    if best.iter().map(|part| part.size).sum::<usize>() > left {
        let mut order: Vec<usize> = (0..chats.len()).collect();
        // One no view shows comes after those any does.
        order.sort_by_key(|at| {
            (
                rank(*at).unwrap_or(usize::MAX),
                chats[*at].phase != Phase::Live,
            )
        });
        let last = |at: usize| rank(at) == Some(0);
        let mut kept: Vec<Part> = chats.iter().map(|_| Part::default()).collect();
        for at in &order {
            let less: [&dyn Fn(usize) -> Part; 2] = [&short, &line];
            let from = usize::from(!last(*at));
            let whole = (from == 0).then(|| std::mem::take(&mut best[*at]));
            let mut parts = whole
                .into_iter()
                .chain(less[from..].iter().map(|part| part(*at)));
            if let Some(part) = parts.find(|part| part.size <= left) {
                left -= part.size;
                kept[*at] = part;
            }
        }
        for at in order.into_iter().filter(|at| !last(*at)) {
            let room = left + kept[at].size;
            if best[at].size > room && rank(at).is_some() {
                best[at] = short(at);
            }
            if best[at].size > room {
                break;
            }
            left = room - best[at].size;
            kept[at] = std::mem::take(&mut best[at]);
        }
        best = kept;
    }
    for (chat, part) in shared.iter_mut().zip(best) {
        for (key, value) in part.fields {
            chat[key] = value;
        }
    }
    shared
}

/// The values `value` counts for in a publish, itself included.
pub(crate) fn values(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(values).sum(),
        Value::Object(fields) => fields.values().map(values).sum(),
        _ => 0,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub(crate) mod tests;
