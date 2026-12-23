//! Claude Code: `projects/<folder>/<session>.jsonl`. Sub-agents have files
//! of their own, deeper.

use {
    super::{App, Chat, Found, files},
    crate::text,
    serde_json::Value,
    std::path::Path,
};

pub(super) fn find(dir: &Path) -> Vec<Found> {
    files(App::Claude, dir, 1, &|name| name.ends_with(".jsonl"))
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let session = one.path.file_stem()?.to_str()?.to_owned();
    let is = |line: &Value, kind: &str| line["type"] == kind && line["isSidechain"] != true;
    let (mut cwd, mut typed) = (None, None);
    for line in text::begins(&one.path).ok()? {
        cwd = cwd.or_else(|| line["cwd"].as_str().map(str::to_owned));
        if typed.is_none() && is(&line, "user") && line["isMeta"] != true {
            typed = text::typed(&text::content(&line["message"]["content"]));
        }
        if cwd.is_some() && typed.is_some() {
            break;
        }
    }
    let (mut title, mut reply) = (None, None);
    for line in text::lines(&text::tail(&one.path).ok()?).rev() {
        title = title.or_else(|| line["aiTitle"].as_str().and_then(text::shown));
        if reply.is_none() && is(&line, "assistant") {
            reply = text::shown(&text::content(&line["message"]["content"]));
        }
        if title.is_some() && reply.is_some() {
            break;
        }
    }
    Some(Chat {
        session,
        cwd: cwd?,
        title: title.or(typed)?,
        reply,
    })
}
