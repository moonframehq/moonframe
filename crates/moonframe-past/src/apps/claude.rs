//! Claude Code: `projects/<folder>/<session>.jsonl`. Sub-agents have files
//! of their own, deeper.

use {
    super::{App, Chat, Each, Found, Look, files},
    crate::text,
    serde::Deserialize,
    serde_json::Value,
    std::path::Path,
};

pub(super) fn find(dir: &Path) -> Vec<Found> {
    files(App::Claude, dir, 1, &|name| name.ends_with(".jsonl"))
}

fn is(line: &Value, kind: &str) -> bool {
    line["type"] == kind && line["isSidechain"] != true
}

pub(super) fn said(one: &Found, look: &Look, each: &mut Each<'_>) {
    text::each(&one.path, look, |line| {
        let text = || text::content(&line["message"]["content"]);
        // Neither notes nor the summary a long chat goes on from were typed.
        let typed = line["isMeta"] != true && line["isCompactSummary"] != true;
        if is(line, "user") && typed {
            each(true, &text())
        } else {
            !is(line, "assistant") || each(false, &text())
        }
    });
}

/// What a line says of its chat, but for what was said.
#[derive(Deserialize)]
struct About {
    cwd: String,
    /// What Claude Code was started as.
    entrypoint: Option<String>,
    #[serde(rename = "isSidechain", default)]
    side: bool,
}

pub(super) fn cwd(one: &Found) -> Option<String> {
    let about = text::heads::<About>(&one.path)
        .ok()?
        .find(|about| !about.side)?;
    // `claude -p` runs for a script. Apps that talk to it for the user, as
    // Sheprd does, are `sdk-ts` and the like.
    (about.entrypoint.as_deref() != Some("sdk-cli")).then_some(about.cwd)
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let session = one.path.file_stem()?.to_str()?.to_owned();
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
