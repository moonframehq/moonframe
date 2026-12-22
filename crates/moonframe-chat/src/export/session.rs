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
        let message = &line["message"];
        let mut content = message["content"].clone();
        for part in content.as_array_mut().into_iter().flatten() {
            if let Some(part) = part.as_object_mut() {
                part.remove("signature");
            }
        }
        let mut kept = json!({ "at": line["timestamp"], "from": kind, "content": content });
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
