//! Pi: `sessions/<folder>/<time>_<session>.jsonl`.

use {
    super::{App, Chat, Found, files},
    crate::text,
    serde_json::Value,
    std::path::Path,
};

pub(super) fn find(dir: &Path) -> Vec<Found> {
    files(App::Pi, dir, 1, &|name| name.ends_with(".jsonl"))
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let mut lines = text::begins(&one.path).ok()?;
    let first = lines.next().filter(|line| line["type"] == "session")?;
    let said = |line: &Value, role: &str| {
        (line["type"] == "message" && line["message"]["role"] == role)
            .then(|| text::content(&line["message"]["content"]))
    };
    let typed = lines.find_map(|line| text::typed(&said(&line, "user")?));
    let tail = text::tail(&one.path).ok()?;
    // The name the user gave it.
    let named = text::lines(&tail)
        .rev()
        .filter(|line| line["type"] == "session_info")
        .find_map(|line| text::shown(line["name"].as_str()?));
    let reply = text::lines(&tail)
        .rev()
        .find_map(|line| text::shown(&said(&line, "assistant")?));
    Some(Chat {
        session: first["id"].as_str()?.to_owned(),
        cwd: first["cwd"].as_str()?.to_owned(),
        title: named.or(typed)?,
        reply,
    })
}
