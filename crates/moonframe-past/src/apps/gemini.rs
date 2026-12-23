//! Gemini: `tmp/<project>/chats/session-<time>-<id>.jsonl`, or one `.json`
//! before that, with the project's folder in `tmp/<project>/.project_root`.

use {
    super::{App, Chat, Found, files},
    crate::text,
    serde_json::Value,
    std::{fs, path::Path},
};

pub(super) fn find(dir: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    for project in fs::read_dir(dir).into_iter().flatten().flatten() {
        found.extend(files(
            App::Gemini,
            &project.path().join("chats"),
            0,
            &|name| {
                name.starts_with("session-")
                    && (name.ends_with(".jsonl") || name.ends_with(".json"))
            },
        ));
    }
    found
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let project = one.path.parent()?.parent()?;
    let cwd = fs::read_to_string(project.join(".project_root")).ok()?;
    let head = text::head(&one.path).ok()?;
    // The older file is one value over many lines.
    let lines: Vec<Value> = match serde_json::from_slice::<Value>(&head) {
        Ok(whole) => vec![whole],
        Err(_) => text::lines(&head).collect(),
    };
    let first = lines.first()?;
    if first["kind"] == "subagent" {
        return None;
    }
    let title = messages(&lines)
        .filter(|message| message["type"] == "user")
        .find_map(|message| text::typed(&text::content(&message["content"])))?;
    let tail: Vec<Value> = text::lines(&text::tail(&one.path).ok()?).collect();
    let late = if tail.is_empty() {
        &lines
    } else {
        &tail
    };
    let reply = messages(late)
        .filter(|message| message["type"] == "gemini")
        .filter_map(|message| text::shown(&text::content(&message["content"])))
        .last();
    Some(Chat {
        session: first["sessionId"].as_str()?.to_owned(),
        cwd: cwd.trim().to_owned(),
        title,
        reply,
    })
}

/// The messages in `lines`: a line each, or in a list of them.
fn messages(lines: &[Value]) -> impl Iterator<Item = &Value> {
    lines.iter().flat_map(|line| {
        [&line["$set"]["messages"], &line["messages"]]
            .into_iter()
            .filter_map(Value::as_array)
            .flatten()
            .chain(std::iter::once(line))
    })
}
