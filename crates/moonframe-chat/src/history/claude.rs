//! Claude's own record of a session, for chats from before there was a
//! history: Claude deletes it after a while, and with it all that was said.

use {
    super::said::Said,
    crate::export::{clean, session},
    moonframe_chat_view::{poke, unframe, without_suggestions},
    serde_json::Value,
    std::{
        fs::File,
        io::{BufRead as _, BufReader},
        path::Path,
        time::UNIX_EPOCH,
    },
};

/// The longest line read: one with a large picture in it holds no words.
const MAX_LINE: usize = 8 << 20;

/// What was said in the session `id`, and when last (Unix ms); None when there
/// is no record of it, or `stop` said to.
pub(super) fn said(id: &str, stop: impl Fn() -> bool) -> Option<(Vec<Said>, u64)> {
    read(&session::file(id)?, stop)
}

/// When the session `id` last went on.
pub(super) fn last(id: &str) -> Option<u64> {
    modified(&File::open(session::file(id)?).ok()?)
}

fn modified(file: &File) -> Option<u64> {
    let changed = file.metadata().ok()?.modified().ok()?;
    let since = changed.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

pub(super) fn read(path: &Path, stop: impl Fn() -> bool) -> Option<(Vec<Said>, u64)> {
    let file = File::open(path).ok()?;
    let last = modified(&file)?;
    let mut said = Vec::new();
    for line in BufReader::new(file).split(b'\n') {
        if stop() {
            return None;
        }
        let line = line.ok()?;
        if line.len() > MAX_LINE {
            continue;
        }
        let Ok(line) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        // Put there by the program, or said to and by a helper of the agent's.
        let on = |key: &str| line.get(key) == Some(&Value::Bool(true));
        if on("isMeta") || on("isCompactSummary") || on("isSidechain") {
            continue;
        }
        let user = match line.get("type").and_then(Value::as_str) {
            Some("user") => true,
            Some("assistant") => false,
            _ => continue,
        };
        for text in texts(&line["message"]["content"]) {
            let text = clean::without_notes(text);
            let text = text.trim();
            let (poke, text) = if user {
                match poke::poked(text) {
                    (Some(by), body) => (Some(by.to_owned()), body.to_owned()),
                    (None, _) => (None, unframe(text).1.to_owned()),
                }
            } else {
                (None, without_suggestions(text, false).into_owned())
            };
            if !text.trim().is_empty() {
                said.push(match user {
                    true => Said {
                        poke,
                        ..Said::user(text)
                    },
                    false => Said::agent(text),
                });
            }
        }
    }
    Some((said, last))
}

/// The texts of a message: not its thoughts, tools and what those said.
fn texts(content: &Value) -> Vec<&str> {
    match content {
        Value::String(text) => vec![text],
        Value::Array(parts) => parts
            .iter()
            .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|part| part.get("text")?.as_str())
            .collect(),
        _ => Vec::new(),
    }
}
