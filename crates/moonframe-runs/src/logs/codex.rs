//! Codex: `sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl`. Its lines
//! begin with their time and kind, and say when a task starts and ends.

use {
    super::{App, Found, Session, add, folders, has, time},
    moonframe_past::{content, typed},
    serde_json::Value,
    std::path::Path,
};

/// How far into a line its time and kinds are.
const HEAD: usize = 240;

pub(super) fn find(dir: &Path, from: i64, found: &mut Vec<Found>) {
    // A session goes on in the log of the day it began: all are looked at,
    // and opened only when they changed.
    for day in folders(dir)
        .flat_map(|year| folders(&year))
        .flat_map(|month| folders(&month))
    {
        add(App::Codex, &day, from, found);
    }
}

pub(super) fn line(bytes: &[u8], session: &mut Session) {
    let head = &bytes[..bytes.len().min(HEAD)];
    if session.id.is_empty() {
        if has(head, r#""session_meta""#) {
            about(bytes, session);
        }
        return;
    }
    let Some(at) = stamp(head) else {
        return;
    };
    if has(head, r#""task_started""#) {
        session.turns.begin(at);
    } else if has(head, r#""task_complete""#) || has(head, r#""turn_aborted""#) {
        session.turns.end(at);
    } else {
        session.turns.step(at);
    }
    if session.typed.is_none() && has(head, r#""role":"user""#) {
        let line: Value = serde_json::from_slice(bytes).unwrap_or_default();
        session.typed = typed(&content(&line["payload"]["content"]));
    }
}

/// The time a line begins with, without reading the rest.
fn stamp(head: &[u8]) -> Option<i64> {
    let key = br#""timestamp":""#;
    let from = memchr::memmem::find(head, key)? + key.len();
    let to = from + memchr::memchr(b'"', &head[from..])?;
    time(std::str::from_utf8(&head[from..to]).ok()?)
}

fn about(bytes: &[u8], session: &mut Session) {
    let line: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let about = &line["payload"];
    let text = |key: &str| about[key].as_str().unwrap_or_default().to_owned();
    session.id = text("id");
    session.cwd = text("cwd");
    // `codex exec` ran for a script.
    session.closed = about["source"] == "exec";
    // One that another started says so in place of the app it was typed in.
    let started = &about["source"]["subagent"];
    if !started.is_null() {
        session.closed = true;
        let spawn = &started["thread_spawn"];
        session.parent = spawn["parent_thread_id"].as_str().map(str::to_owned);
        let role = spawn["agent_nickname"].as_str().or(started.as_str());
        session.named = role.map(str::to_owned);
    }
}
