//! Codex: `sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl`.

use {
    super::{App, Chat, Each, Found, Look, files},
    crate::text,
    serde::Deserialize,
    serde_json::Value,
    std::path::Path,
};

pub(super) fn find(dir: &Path) -> Vec<Found> {
    files(App::Codex, dir, 3, &|name| {
        name.starts_with("rollout-") && name.ends_with(".jsonl")
    })
}

/// What `role` said in `line`.
fn message(line: &Value, role: &str) -> Option<String> {
    let message = &line["payload"];
    (message["type"] == "message" && message["role"] == role)
        .then(|| text::content(&message["content"]))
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

/// The first line, but for the instructions it carries.
#[derive(Deserialize)]
struct Meta {
    payload: About,
}

#[derive(Deserialize)]
struct About {
    cwd: String,
    #[serde(default)]
    source: Value,
}

/// A sub-agent's source is a table; `codex exec` ran for a script.
fn users(source: &Value) -> bool {
    !source.is_object() && source != "exec"
}

pub(super) fn cwd(one: &Found) -> Option<String> {
    let about = text::heads::<Meta>(&one.path).ok()?.next()?.payload;
    users(&about.source).then_some(about.cwd)
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let mut lines = text::begins(&one.path).ok()?;
    // Its first releases wrote no folder, without which none can go on.
    let first = lines.next().filter(|line| line["type"] == "session_meta")?;
    let about = &first["payload"];
    if !users(&about["source"]) {
        return None;
    }
    let title = lines.find_map(|line| text::typed(&message(&line, "user")?))?;
    let tail = text::tail(&one.path).ok()?;
    let reply = text::lines(&tail)
        .rev()
        .find_map(|line| text::shown(&message(&line, "assistant")?));
    Some(Chat {
        session: about["id"].as_str()?.to_owned(),
        cwd: about["cwd"].as_str()?.to_owned(),
        title,
        reply,
    })
}
