//! Codex: `sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl`.

use {
    super::{App, Chat, Found, files},
    crate::text,
    serde_json::Value,
    std::path::Path,
};

pub(super) fn find(dir: &Path) -> Vec<Found> {
    files(App::Codex, dir, 3, &|name| {
        name.starts_with("rollout-") && name.ends_with(".jsonl")
    })
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let mut lines = text::begins(&one.path).ok()?;
    // Its first releases wrote no folder, without which none can go on.
    let first = lines.next().filter(|line| line["type"] == "session_meta")?;
    let about = &first["payload"];
    // A sub-agent's source is a table; `codex exec` ran for a script.
    if about["source"].is_object() || about["source"] == "exec" {
        return None;
    }
    let said = |line: &Value, role: &str| {
        let message = &line["payload"];
        (message["type"] == "message" && message["role"] == role)
            .then(|| text::content(&message["content"]))
    };
    let title = lines.find_map(|line| text::typed(&said(&line, "user")?))?;
    let tail = text::tail(&one.path).ok()?;
    let reply = text::lines(&tail)
        .rev()
        .find_map(|line| text::shown(&said(&line, "assistant")?));
    Some(Chat {
        session: about["id"].as_str()?.to_owned(),
        cwd: about["cwd"].as_str()?.to_owned(),
        title,
        reply,
    })
}
