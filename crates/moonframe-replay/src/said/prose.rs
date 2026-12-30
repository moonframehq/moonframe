//! What a chat's data holds besides messages: thoughts, commands and their
//! output, questions, plans. Only what is known to be none of it stays.

use serde_json::{Map, Value};

/// Shown in place of what was left out.
pub(super) const HIDDEN: &str = "…";

/// Fields of a chat's view, and of its rows, whose text is the app's own
/// words, a name or an id rather than what was said.
const PLAIN: &[&str] = &[
    // keep-sorted start
    "author",
    "call_id",
    "end",
    "entry",
    "from",
    "id",
    "key",
    "kind",
    "level",
    "output_key",
    "path",
    "priority",
    "run",
    "state",
    "status",
    "to",
    "took",
    "turn",
    "type",
    // keep-sorted end
];

/// What of a view can hold what was said, thought or asked.
const TALK: &[&str] = &[
    // keep-sorted start
    "activities",
    "message",
    "opened",
    "permissions",
    "plan",
    "queue",
    "subagents",
    "suggestions",
    // keep-sorted end
];

/// What of the chats' data tells of chats beside the open ones: earlier ones,
/// copies, those of other machines.
const ELSEWHERE: &[&str] = &["copies", "helpers", "history", "hosts", "saved", "versions"];

/// Fields there that quote a chat.
const QUOTES: &[&str] = &[
    // keep-sorted start
    "answer",
    "answers",
    "around",
    "command",
    "current",
    "detail",
    "details",
    "gist",
    "last",
    "message",
    "output",
    "prompt",
    "question",
    "reply",
    "summary",
    "text",
    "transcript",
    // keep-sorted end
];

/// Leaves out all but the messages, which are marks by now.
pub(super) fn hide(chats: &mut Value) {
    for chat in super::each_chat(chats) {
        if let Some(raw) = chat.get_mut("transcript") {
            raw.take();
        }
        let Some(view) = chat.get_mut("view").and_then(Value::as_object_mut) else {
            continue;
        };
        for (key, value) in view.iter_mut() {
            match key.as_str() {
                "rows" => value.as_array_mut().into_iter().flatten().for_each(row),
                key if TALK.contains(&key) => all_but_plain(value),
                _ => {},
            }
        }
    }
    let elsewhere = chats.as_object_mut().into_iter().flatten();
    for (_, value) in elsewhere.filter(|(key, _)| ELSEWHERE.contains(&key.as_str())) {
        quotes(value);
    }
}

fn hidden(text: &mut String) {
    if !text.is_empty() {
        HIDDEN.clone_into(text);
    }
}

/// Leaves out every text in `value` but the [`PLAIN`] ones.
fn all_but_plain(value: &mut Value) {
    match value {
        Value::String(text) => hidden(text),
        Value::Array(items) => items.iter_mut().for_each(all_but_plain),
        Value::Object(fields) => fields
            .iter_mut()
            .filter(|(key, _)| !PLAIN.contains(&key.as_str()))
            .for_each(|(_, value)| all_but_plain(value)),
        _ => {},
    }
}

/// Leaves out what quotes a chat, wherever it is in `value`.
fn quotes(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(quotes),
        Value::Object(fields) => {
            for (key, value) in fields.iter_mut() {
                match QUOTES.contains(&key.as_str()) {
                    true => all_but_plain(value),
                    false => quotes(value),
                }
            }
        },
        _ => {},
    }
}

fn row(row: &mut Value) {
    let Some(fields) = row.as_object_mut() else {
        return;
    };
    let kind = fields.get("type").and_then(Value::as_str);
    match kind.unwrap_or_default() {
        // Marks, files' names, and who a guest was.
        "user" | "answer" => {},
        // In the app's own words.
        "handoff" | "image" | "turn" => {},
        "thought" => thought(fields),
        "tools" => tools(fields),
        "shell" => {
            all_but_plain(row);
            row["command"] = "A command".into();
        },
        _ => all_but_plain(row),
    }
}

fn thought(fields: &mut Map<String, Value>) {
    fields.insert("gist".to_owned(), "Thought about it".into());
    fields.insert("text".to_owned(), HIDDEN.into());
}

/// A group of calls keeps its files, and what it is called when that only
/// counts them: `Read 3 files, ran 2 commands`.
fn tools(fields: &mut Map<String, Value>) {
    let counts = fields.get("count").and_then(Value::as_u64) > Some(1);
    let mut only = None;
    let items = fields.get_mut("items").and_then(Value::as_array_mut);
    for item in items.into_iter().flatten().filter_map(Value::as_object_mut) {
        if item.get("type").and_then(Value::as_str) == Some("thought") {
            thought(item);
            continue;
        }
        let did = did(item.get("kind").and_then(Value::as_str));
        only.get_or_insert(did);
        item.insert("title".to_owned(), did.into());
        item.remove("detail");
    }
    if !counts {
        fields.insert("title".to_owned(), only.unwrap_or("Used a tool").into());
    }
    if let Some(current) = fields.get_mut("current") {
        *current = "Working".into();
    }
}

/// What a call of this kind did, without saying to what.
fn did(kind: Option<&str>) -> &'static str {
    match kind.unwrap_or_default() {
        "read" => "Read a file",
        "edit" => "Edited a file",
        "delete" => "Deleted a file",
        "move" => "Moved a file",
        "search" => "Searched",
        "execute" => "Ran a command",
        "think" => "Thought about it",
        "fetch" => "Read a page",
        "subagent" => "Asked a helper",
        _ => "Used a tool",
    }
}
