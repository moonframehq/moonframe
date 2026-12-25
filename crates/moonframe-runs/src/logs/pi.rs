//! Pi: `sessions/<folder>/<time>_<id>.jsonl`.

use {
    super::{App, Found, Session, add, folders, time},
    moonframe_past::{content, typed},
    serde_json::Value,
    std::path::Path,
};

pub(super) fn find(dir: &Path, from: i64, found: &mut Vec<Found>) {
    for project in folders(dir) {
        add(App::Pi, &project, from, found);
    }
}

pub(super) fn line(bytes: &[u8], session: &mut Session) {
    let Ok(line) = serde_json::from_slice::<Value>(bytes) else {
        return;
    };
    let at = line["timestamp"].as_str().and_then(time);
    if line["type"] == "session" {
        let text = |key: &str| line[key].as_str().unwrap_or_default().to_owned();
        (session.id, session.cwd) = (text("id"), text("cwd"));
    }
    let (Some(at), message) = (at, &line["message"]) else {
        return;
    };
    match message["role"].as_str() {
        Some("user") => {
            if session.typed.is_none() {
                session.typed = typed(&content(&message["content"]));
            }
            session.turns.begin(at);
        },
        Some("assistant") if message["stopReason"] != "toolUse" => session.turns.end(at),
        Some(_) => session.turns.step(at),
        None => {},
    }
}
