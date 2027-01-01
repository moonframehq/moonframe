//! Pi: `sessions/<folder>/<time>_<session>.jsonl`.

use {
    super::{App, Chat, Each, Found, Look, files},
    crate::text,
    serde::Deserialize,
    serde_json::Value,
    std::path::Path,
};

pub(super) fn find(dir: &Path) -> Vec<Found> {
    files(App::Pi, dir, 1, &|name| name.ends_with(".jsonl"))
}

/// What `role` said in `line`.
fn message(line: &Value, role: &str) -> Option<String> {
    (line["type"] == "message" && line["message"]["role"] == role)
        .then(|| text::content(&line["message"]["content"]))
}

pub(super) fn said(one: &Found, look: &Look, each: &mut Each<'_>) {
    text::each(&one.path, look, |line| {
        if let Some(text) = message(line, "user") {
            each(true, &text)
        } else {
            message(line, "assistant").is_none_or(|text| each(false, &text))
        }
    });
}

/// The first line.
#[derive(Deserialize)]
struct Session {
    cwd: String,
}

pub(super) fn cwd(one: &Found) -> Option<String> {
    let session = text::heads::<Session>(&one.path).ok()?.next()?;
    Some(session.cwd)
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let mut lines = text::begins(&one.path).ok()?;
    let first = lines.next().filter(|line| line["type"] == "session")?;
    let typed = lines.find_map(|line| text::typed(&message(&line, "user")?));
    let tail = text::tail(&one.path).ok()?;
    // The name the user gave it.
    let named = text::lines(&tail)
        .rev()
        .filter(|line| line["type"] == "session_info")
        .find_map(|line| text::shown(line["name"].as_str()?));
    let reply = text::lines(&tail)
        .rev()
        .find_map(|line| text::shown(&message(&line, "assistant")?));
    Some(Chat {
        session: first["id"].as_str()?.to_owned(),
        cwd: first["cwd"].as_str()?.to_owned(),
        title: named.or(typed)?,
        reply,
    })
}
