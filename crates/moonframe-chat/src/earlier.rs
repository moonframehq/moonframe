//! The rows before those a chat's view keeps, a page at a time, for a reader
//! who scrolls back: `{ earlier = key, chat }` answers with those before the
//! row `key` names, oldest first, as `{ chat, rows, more, missing }`. `more`
//! says whether to ask again, before the first of them, and `missing` that
//! what came before was not kept.
//!
//! The transcript here has the latest entries. What it let go of the chat's
//! program still has on disk, so past its first entry that is asked, and its
//! answer comes to the one who asked. No page goes through `app.chat`, which
//! holds only so many values and is shared again as an answer streams.

use {
    crate::{Phase, State, lock, room, send, send_command},
    herdr_chat_protocol::{Command, CommandId, Entry, EntryId},
    moonframe_chat_view::{Limits, Page, Row, ToolItem},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::sync::Mutex,
};

/// What a page has of each row. A message holds only so many values, and a
/// group of calls takes the most.
const LIMITS: Limits = Limits {
    rows: 60,
    answer: 64 * 1024,
    group: 24,
    ..Limits::FULL
};
/// The values a page's rows may take, of `moonframe_providers::MAX_ENTRIES`.
const MAX_VALUES: usize = 8_000;
/// About how many bytes of text a page's rows may take: who reads it back
/// keeps the pages in a component's own 8 MiB.
const MAX_BYTES: usize = 512 * 1024;
/// The files one call of a group names, and the diagrams a group does, where
/// a row alone would take more values than that.
const MAX_FILES: usize = 40;
/// The most entries asked of the program at a time.
const ENTRIES: u32 = 200;

/// Answers with the rows before `message`'s, or asks the chat's program for
/// them, which [`arrived`] then answers with.
pub(crate) fn ask(
    shared: &Mutex<State>,
    (from, owner): (&str, &str),
    message: &Value,
) -> Result<Option<Value>, String> {
    let text = |key: &str| message.get(key).and_then(Value::as_str);
    let id = text("chat").unwrap_or_default();
    let before = text("earlier")
        .and_then(|key| key.strip_prefix('e')?.parse().ok())
        .map(EntryId)
        .ok_or("which row?")?;
    let mut state = lock(shared);
    let chat = state
        .chat(id)
        .filter(|chat| chat.owner == owner)
        .ok_or("no such chat")?;
    let told = chat.told().ok_or("the chat is not ready yet")?;
    let page = Page::with_activities(
        &told.entries,
        &told.activities,
        before,
        told.truncated,
        &LIMITS,
    );
    let truncated = told.truncated;
    if !page.rows.is_empty() {
        let more = page.more || truncated;
        return Ok(Some(answer(id, page, more, false)));
    }
    if !truncated || chat.phase != Phase::Live {
        return Ok(Some(answer(id, page, false, truncated)));
    }
    let command = Command::LoadHistory {
        before,
        limit: ENTRIES,
    };
    let reply = message
        .get("id")
        .cloned()
        .unwrap_or_else(|| json!("earlier"));
    send_command(&mut state, from, id, command, (reply, "earlier"))
}

/// Answers whoever asked for the page of older `entries` that came.
pub(crate) fn arrived(
    state: &mut State,
    host: &Handle,
    command: CommandId,
    entries: &[Entry],
    has_more: bool,
    trimmed: bool,
) {
    let Some(pending) = state.pending.remove(&command) else {
        return;
    };
    let activities = state
        .chat(&pending.chat)
        .and_then(|chat| chat.told())
        .map(|t| t.activities.as_slice())
        .unwrap_or_default();
    let mut page = Page::with_activities(entries, activities, EntryId(u64::MAX), has_more, &LIMITS);
    // The original output of a call is read from the transcript here, which
    // no longer has these.
    for row in &mut page.rows {
        let Row::Tools(group) = row else {
            continue;
        };
        for item in &mut group.items {
            if let ToolItem::Tool(tool) = item {
                tool.output_key = None;
            }
        }
    }
    // Asking again with nothing older to name would only answer the same.
    let more = (page.more || has_more) && !page.rows.is_empty();
    let mut answer = answer(&pending.chat, page, more, trimmed && !more);
    answer["reply"] = pending.reply;
    answer["action"] = json!(pending.action);
    answer["ok"] = json!(true);
    send(host, &pending.to, &answer);
}

fn answer(chat: &str, page: Page, more: bool, missing: bool) -> Value {
    let mut left = (MAX_VALUES, MAX_BYTES);
    let mut rows: Vec<Value> = Vec::new();
    let count = page.rows.len();
    for row in page.rows.into_iter().rev() {
        let mut row = serde_json::to_value(row).unwrap_or_default();
        let mut size = room::values(&row);
        if size > MAX_VALUES {
            cut(&mut row);
            size = room::values(&row);
        }
        // The rest comes with the next page.
        let text = text(&row);
        if (size > left.0 || text > left.1) && !rows.is_empty() {
            break;
        }
        left = (left.0.saturating_sub(size), left.1.saturating_sub(text));
        rows.push(row);
    }
    rows.reverse();
    let more = more || rows.len() < count;
    json!({ "chat": chat, "rows": rows, "more": more, "missing": missing && !more })
}

/// The bytes of text in `value`.
fn text(value: &Value) -> usize {
    match value {
        Value::String(text) => text.len(),
        Value::Array(items) => items.iter().map(text).sum(),
        Value::Object(fields) => fields.values().map(text).sum(),
        _ => 0,
    }
}

/// Cuts the lists within a group of calls that have no bound of their own; a
/// call counts the files it no longer names as `more_files`.
fn cut(row: &mut Value) {
    if let Some(diagrams) = row.get_mut("diagrams").and_then(Value::as_array_mut) {
        diagrams.truncate(MAX_FILES);
    }
    let items = row.get_mut("items").and_then(Value::as_array_mut);
    for item in items.into_iter().flatten() {
        let Some(files) = item.get_mut("files").and_then(Value::as_array_mut) else {
            continue;
        };
        let more = files.len().saturating_sub(MAX_FILES);
        if more == 0 {
            continue;
        }
        files.truncate(MAX_FILES);
        item["more_files"] = json!(more);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
