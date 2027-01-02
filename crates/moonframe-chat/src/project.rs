//! A chat as `app.chat` shares it: its record, and what a view draws of its
//! transcript (moonframe-chat-view's `ChatView`), whole for the chats
//! shown and its last rows for the others, or less (see `room`).
//!
//! With `raw`, herdr's own transcript (see herdr-chat-protocol's
//! `Transcript`) comes too, trimmed to what a view can hold.
//! The latest entries are kept, long texts are cut from the front (an
//! answer's end is what is being read), pictures lose their bytes, and a
//! file change keeps its path and line counts, not both whole files.

use {
    crate::{Chat, Phase, setup},
    herdr_chat_protocol::Transcript,
    moonframe_chat_view::{Limits, clock, prepare, stop_subagents, without_suggestions},
    serde_json::{Map, Value, json},
};

/// What `app.chat` shares of `chat` whatever room there is: its record.
pub(crate) fn record(chat: &Chat) -> Value {
    let (status, error) = match &chat.phase {
        Phase::Starting => ("starting", None),
        Phase::Live => ("live", None),
        Phase::Reconnecting => ("reconnecting", None),
        Phase::Ended(why) => ("ended", Some(why.clone())),
        Phase::Failed(why) => ("failed", Some(why.clone())),
    };
    let mut record = json!({
        "id": chat.id,
        "owner": chat.owner,
        "agent": chat.agent,
        "cwd": chat.cwd,
        "created": chat.created,
        "status": status,
        "error": error,
        "session": chat.session,
        "favorite": chat.favorite,
        "waiting": waiting(chat),
        "view": null,
    });
    // Also of a chat whose `view`, which has it as its title, is not loaded.
    if let Some(name) = &chat.past.name {
        record["name"] = json!(name);
    }
    // Only while it waits: the list's room is counted in values.
    if let Some(asks) = asks(chat) {
        record["asks"] = json!(asks);
    }
    if chat.unbriefed {
        record["unbriefed"] = json!(true);
    }
    if chat.sheprds {
        record["sheprds"] = true.into();
    }
    if let Some(host) = chat.shared_host() {
        record["host"] = host;
    }
    if let Some(sign_in) = setup::of_chat(chat) {
        record["sign_in"] = sign_in;
    }
    record
}

/// Whether its agent asked something and waits for the user's answer, for a
/// reader that may not have what it asked.
fn waiting(chat: &Chat) -> bool {
    chat.phase == Phase::Live
        && (chat.transcript.as_ref()).is_some_and(|transcript| !transcript.permissions.is_empty())
}

/// What its agent waits on the user for, as a word a list may show without
/// what was asked: `"question"` for a question with choices, `"permission"`
/// for anything else, `None` when it waits for nothing.
fn asks(chat: &Chat) -> Option<&'static str> {
    if !waiting(chat) {
        return None;
    }
    let first = (chat.transcript.as_ref()).and_then(|transcript| transcript.permissions.first())?;
    Some(if first.question.is_some() {
        "question"
    } else {
        "permission"
    })
}

/// What a view draws of `chat` at `now_ms`, within `limits`, and with `raw`
/// that many of its transcript's last entries: fields for its [`record`].
pub(crate) fn shown(
    chat: &Chat,
    limits: &Limits,
    raw: Option<usize>,
    now_ms: u64,
) -> Vec<(&'static str, Value)> {
    let Some(whole) = chat.told() else {
        return Vec::new();
    };
    let mut view = prepare(whole, limits);
    if chat.agent == "moltis" && chat.phase != Phase::Live {
        view.permissions.clear();
    }
    let needs_model = chat.agent == "moltis"
        && crate::models::refresh::session(&mut view)
        && chat.host.is_none()
        && chat.phase == Phase::Live;
    chat.ran.place(&mut view.rows, view.hidden);
    if limits.subagents > 0 {
        view.opened = chat.opened.steps(whole);
    }
    crate::subagents::moltis(chat, whole, &mut view, limits.subagents);
    // Nothing runs once its program ended, whatever was told last.
    if matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_)) {
        stop_subagents(&mut view);
    }
    if let Some(name) = &chat.past.name {
        view.title = Some(name.clone());
    }
    clock(&mut view, now_ms);
    let mut fields = vec![("view", serde_json::to_value(view).unwrap_or_default())];
    if needs_model {
        fields.push(("needs_model", Value::Bool(true)));
    }
    if let Some(entries) = raw {
        fields.push(("transcript", transcript(whole, entries)));
    }
    fields
}

/// Entries shared, from the end, of the chat in view and of the others;
/// `hidden` counts those left out.
pub(crate) const FULL_ENTRIES: usize = 160;
pub(crate) const SHORT_ENTRIES: usize = 6;
/// The agent's answers and thoughts, in bytes: markdown views take a lot.
const MAX_ANSWER: usize = 256 * 1024;
/// Anything else that is text: what one string in a view may hold.
const MAX_TEXT: usize = 15 * 1024;
/// A tool's own output, in bytes.
const MAX_TOOL_TEXT: usize = 4 * 1024;
/// Slash commands shared, for completing `/`.
const MAX_COMMANDS: usize = 200;

/// Whether `chat`'s view shows a clock that moves: a turn or background
/// work running in a chat still attached. A chat whose program ended keeps
/// its last transcript, which may say a turn runs; nothing runs there.
pub(crate) fn ticking(chat: &Chat) -> bool {
    if chat.phase != Phase::Live {
        return false;
    }
    chat.transcript.as_ref().is_some_and(|transcript| {
        transcript.status == herdr_chat_protocol::Status::Working
            || transcript
                .activities
                .iter()
                .any(|activity| activity.is_running())
    })
}

pub(crate) fn transcript(transcript: &Transcript, max_entries: usize) -> Value {
    let Ok(Value::Object(mut fields)) = serde_json::to_value(transcript) else {
        return Value::Null;
    };
    if let Some(Value::Array(entries)) = fields.get_mut("entries") {
        let hidden = entries.len().saturating_sub(max_entries);
        entries.drain(..hidden);
        for entry in entries.iter_mut() {
            if let Some(Value::Object(kind)) = entry.get_mut("kind") {
                trim_entry(kind);
            }
        }
        fields.insert("hidden".to_owned(), json!(hidden));
    }
    if let Some(Value::Array(commands)) = fields.get_mut("commands") {
        commands.truncate(MAX_COMMANDS);
    }
    for key in ["queued", "permissions", "plan"] {
        if let Some(Value::Array(items)) = fields.get_mut(key) {
            for item in items {
                cut_strings(item, MAX_TEXT);
            }
        }
    }
    Value::Object(fields)
}

fn trim_entry(kind: &mut Map<String, Value>) {
    match kind.get("type").and_then(Value::as_str) {
        Some("agent") => {
            if let Some(Value::String(text)) = kind.get_mut("text") {
                *text = without_suggestions(text, false).into_owned();
            }
            cut_field(kind, "text", MAX_ANSWER);
        },
        Some("thought") => cut_field(kind, "text", MAX_ANSWER),
        Some("image") => {
            if let Some(Value::Object(image)) = kind.get_mut("image") {
                image.remove("data");
            }
        },
        Some("tool") => {
            cut_field(kind, "title", MAX_TEXT);
            if let Some(Value::Array(content)) = kind.get_mut("content") {
                for part in content {
                    if let Value::Object(part) = part {
                        trim_tool_content(part);
                    }
                }
            }
        },
        _ => {
            for (_, value) in kind.iter_mut() {
                cut_strings(value, MAX_TEXT);
            }
        },
    }
}

fn trim_tool_content(part: &mut Map<String, Value>) {
    match part.get("type").and_then(Value::as_str) {
        Some("text") => cut_field(part, "text", MAX_TOOL_TEXT),
        Some("diff") => {
            let count = |text: Option<&Value>| {
                text.and_then(Value::as_str)
                    .map_or(0, |text| text.lines().count())
            };
            let new = count(part.get("new"));
            let old = count(part.get("old"));
            part.remove("new");
            part.remove("old");
            part.insert("new_lines".to_owned(), json!(new));
            part.insert("old_lines".to_owned(), json!(old));
        },
        Some("image") => {
            if let Some(Value::Object(image)) = part.get_mut("image") {
                image.remove("data");
            }
        },
        _ => {},
    }
}

fn cut_field(fields: &mut Map<String, Value>, key: &str, max: usize) {
    if let Some(value) = fields.get_mut(key) {
        cut_strings(value, max);
    }
}

/// Cuts every string in `value` to its last `max` bytes.
fn cut_strings(value: &mut Value, max: usize) {
    match value {
        Value::String(text) if text.len() > max => {
            let mut cut = text.len() - max;
            while !text.is_char_boundary(cut) {
                cut += 1;
            }
            text.replace_range(..cut, "…");
        },
        Value::Array(items) => items.iter_mut().for_each(|item| cut_strings(item, max)),
        Value::Object(fields) => fields.values_mut().for_each(|item| cut_strings(item, max)),
        _ => {},
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
