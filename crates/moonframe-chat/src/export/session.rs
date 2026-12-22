//! Claude's own record of a session, `~/.claude/projects/<folder>/<id>.jsonl`:
//! what each tool was given and said, whole, where the chat program's
//! transcript keeps what it draws. The record also holds the user's account,
//! settings, skills and instructions of their own, so only the conversation
//! is taken from it.

use {
    serde_json::{Value, json},
    std::{fs, path::PathBuf},
};

/// The conversation of the session `id`, a message per line.
pub(super) fn claude(id: &str) -> Option<String> {
    let named = !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    let root = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::home_dir()?.join(".claude")))?;
    let path = fs::read_dir(root.join("projects"))
        .ok()
        .filter(|_| named)?
        .flatten()
        .map(|folder| folder.path().join(format!("{id}.jsonl")))
        .find(|path| path.is_file())?;
    Some(conversation(&fs::read_to_string(path).ok()?))
}

/// Notes put in what is said by Claude's own program and by Sheprd's: the
/// user's setup and what it recalls of other projects, not the conversation.
const NOTES: [(&str, &str); 2] = [
    ("<system-reminder>", "</system-reminder>"),
    ("<sheprd ", "</sheprd>"),
];

/// The messages in `record`, each with only what was said.
pub(super) fn conversation(record: &str) -> String {
    let mut out = String::new();
    for line in record.lines() {
        let Ok(line) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let kind = line.get("type").and_then(Value::as_str);
        let Some(kind @ ("user" | "assistant")) = kind else {
            continue;
        };
        // Put there by the program, such as a skill's text.
        let on = |key: &str| line.get(key) == Some(&Value::Bool(true));
        if on("isMeta") || on("isCompactSummary") {
            continue;
        }
        let message = &line["message"];
        let mut kept = json!({
            "at": line["timestamp"], "from": kind, "content": said(&message["content"]),
        });
        for key in ["model", "usage"] {
            if let Some(value) = message.get(key) {
                kept[key] = value.clone();
            }
        }
        out.push_str(&kept.to_string());
        out.push('\n');
    }
    out
}

/// A message's or a tool's `content`: its known parts and fields alone, and
/// no pictures, which the transcript's own files are for.
fn said(content: &Value) -> Value {
    match content {
        Value::String(text) => json!(without_notes(text)),
        Value::Array(parts) => parts.iter().map(part).collect(),
        _ => Value::Null,
    }
}

fn part(part: &Value) -> Value {
    let kind = part.get("type").and_then(Value::as_str).unwrap_or_default();
    let text = |key: &str| without_notes(part.get(key).and_then(Value::as_str).unwrap_or_default());
    match kind {
        "text" | "thinking" => json!({ "type": kind, "text": text(kind) }),
        "tool_use" => json!({
            "type": kind, "id": part["id"], "name": part["name"], "input": part["input"],
        }),
        "tool_result" => json!({
            "type": kind, "tool_use_id": part["tool_use_id"], "is_error": part["is_error"],
            "content": said(&part["content"]),
        }),
        _ => json!({ "type": kind, "left_out": true }),
    }
}

/// `text` without the programs' notes; one with no end goes to the end.
fn without_notes(text: &str) -> String {
    let mut text = text.to_owned();
    for (open, close) in NOTES {
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some((before, note)) = rest.split_once(open) {
            out.push_str(before);
            rest = note.split_once(close).map_or("", |(_, after)| after);
        }
        text = out + rest;
    }
    text
}

/// What the app put before the first prompt in a `conversation`.
pub(super) fn brief(conversation: &str) -> Option<String> {
    conversation.lines().find_map(|line| {
        let line: Value = serde_json::from_str(line).ok()?;
        let content = line.get("content")?;
        let text = content.as_str().or_else(|| {
            content
                .as_array()?
                .iter()
                .find_map(|part| part.get("text")?.as_str())
        })?;
        // The chat program may put a note of its own first.
        let framed = &text[text.find("<app-context>")?..];
        moonframe_chat_view::unframe(framed).0.map(str::to_owned)
    })
}
