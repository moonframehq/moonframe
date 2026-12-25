//! Claude Code: `projects/<folder>/<session>.jsonl`, and for the agents a
//! session starts `<folder>/<session>/subagents/agent-<id>.jsonl`, each with a
//! `.meta.json` that says what it was for.

use {
    super::{App, Found, Session, add, folders, has, time},
    moonframe_past::{content, typed},
    serde::{Deserialize, de::IgnoredAny},
    serde_json::Value,
    std::{borrow::Cow, path::Path},
};

pub(super) fn find(dir: &Path, from: i64, found: &mut Vec<Found>) {
    for project in folders(dir) {
        add(App::Claude, &project, from, found);
        for session in folders(&project) {
            add(App::Claude, &session.join("subagents"), from, found);
        }
    }
}

/// What the log's place says of it.
pub(super) fn name(path: &Path, session: &mut Session) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let folder = path.parent().filter(|dir| dir.ends_with("subagents"));
    let parent = folder.and_then(Path::parent).and_then(Path::file_name);
    let Some(parent) = parent else {
        session.id = stem.into_owned();
        return;
    };
    let parent = parent.to_string_lossy();
    session.id = format!("{parent}/{stem}");
    session.parent = Some(parent.into_owned());
    session.helper = true;
    let about = std::fs::read(path.with_extension("meta.json")).ok();
    let about: Option<Value> = about.and_then(|about| serde_json::from_slice(&about).ok());
    if let Some(about) = about {
        session.named = about["description"].as_str().map(str::to_owned);
    }
}

/// Only what is needed: what tools answered makes up most of a log, and is
/// passed over.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    #[serde(borrow, default)]
    r#type: Cow<'a, str>,
    #[serde(borrow, default)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    cwd: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    ai_title: Option<Cow<'a, str>>,
    #[serde(default)]
    is_meta: bool,
    #[serde(borrow, default)]
    message: Option<Message<'a>>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow, default)]
    stop_reason: Option<Cow<'a, str>>,
    #[serde(default)]
    #[allow(dead_code, reason = "named so that it is skipped, not kept")]
    content: IgnoredAny,
}

pub(super) fn line(bytes: &[u8], session: &mut Session) {
    // What was sent to the model, whole, and no news.
    if bytes.starts_with(br#"{"type":"api-request"#) {
        return;
    }
    if bytes.starts_with(br#"{"type":"derived-from""#) {
        return derived(bytes, session);
    }
    let Ok(line) = serde_json::from_slice::<Line<'_>>(bytes) else {
        return;
    };
    if let Some(title) = line.ai_title {
        session.named = Some(title.into_owned());
    }
    let Some(at) = line.timestamp.as_deref().and_then(time) else {
        return;
    };
    if session.cwd.is_empty()
        && let Some(cwd) = line.cwd
    {
        session.cwd = cwd.into_owned();
    }
    match &*line.r#type {
        "user" => {
            if line.is_meta {
                return session.turns.step(at);
            }
            if has(bytes, "[Request interrupted by user") && interrupted(bytes) {
                return session.turns.end(at);
            }
            if session.typed.is_none() {
                session.typed = said(bytes).and_then(|text| typed(&text));
            }
            if has(bytes, r#"\"worktrees\":[{"#) {
                worktrees(bytes, at, session);
            }
            session.turns.begin(at);
        },
        "assistant" => {
            session.turns.step(at);
            let reason = line.message.and_then(|message| message.stop_reason);
            // `tool_use` and `pause_turn` go on.
            if let Some("end_turn" | "stop_sequence" | "max_tokens" | "refusal") = reason.as_deref()
            {
                session.turns.end(at);
            }
        },
        "attachment" | "call-started" => session.turns.step(at),
        _ => {},
    }
}

fn said(bytes: &[u8]) -> Option<String> {
    let line: Value = serde_json::from_slice(bytes).ok()?;
    Some(content(&line["message"]["content"]))
}

/// Whether the user stopped it, rather than a tool's answer saying so.
fn interrupted(bytes: &[u8]) -> bool {
    said(bytes).is_some_and(|text| text.starts_with("[Request interrupted by user"))
}

/// A session says which others it came out of: one it goes on from, or the
/// one that ran it as a program.
fn derived(bytes: &[u8], session: &mut Session) {
    let line: Value = serde_json::from_slice(bytes).unwrap_or_default();
    for other in line["sessions"].as_array().into_iter().flatten() {
        let Some(id) = other["id"].as_str().filter(|id| *id != session.id) else {
            continue;
        };
        match other["via"].as_str() {
            Some("subprocess") if session.parent.is_none() => {
                session.parent = Some(id.to_owned());
            },
            Some("resume") if !session.after.iter().any(|after| after == id) => {
                session.after.push(id.to_owned());
            },
            _ => {},
        }
    }
}

/// Finds what `sheprd worktree create --json` answered.
fn worktrees(bytes: &[u8], at: i64, session: &mut Session) {
    let line: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let mut texts = Vec::new();
    for part in line["message"]["content"].as_array().into_iter().flatten() {
        if part["type"] == "tool_result" {
            texts.push(content(&part["content"]));
        }
    }
    for text in texts {
        for line in text
            .lines()
            .filter(|line| line.starts_with(r#"{"worktrees":[{"#))
        {
            let made: Value = serde_json::from_str(line).unwrap_or_default();
            for tree in made["worktrees"].as_array().into_iter().flatten() {
                if let Some(path) = tree["path"].as_str() {
                    session.spawned.push((at, path.to_owned()));
                }
            }
        }
    }
}
