//! Copilot: `session-state/<session>/events.jsonl`, there once something
//! was said.

use {
    super::{App, Chat, Each, Found, Look, files},
    crate::text,
    serde::Deserialize,
    std::path::Path,
};

pub(super) fn find(dir: &Path) -> Vec<Found> {
    files(App::Copilot, dir, 1, &|name| name == "events.jsonl")
}

pub(super) fn said(one: &Found, look: &Look, each: &mut Each<'_>) {
    text::each(&one.path, look, |line| {
        let text = || text::content(&line["data"]["content"]);
        match line["type"].as_str() {
            Some("user.message") => each(true, &text()),
            Some("assistant.message") => each(false, &text()),
            _ => true,
        }
    });
}

/// The first line.
#[derive(Deserialize)]
struct Start {
    data: About,
}

#[derive(Deserialize)]
struct About {
    context: Context,
}

#[derive(Deserialize)]
struct Context {
    cwd: String,
}

pub(super) fn cwd(one: &Found) -> Option<String> {
    let start = text::heads::<Start>(&one.path).ok()?.next()?;
    Some(start.data.context.cwd)
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let (mut session, mut cwd, mut title) = (None, None, None);
    for line in text::begins(&one.path).ok()? {
        let data = &line["data"];
        match line["type"].as_str() {
            Some("session.start") => {
                session = data["sessionId"].as_str().map(str::to_owned);
                cwd = data["context"]["cwd"].as_str().map(str::to_owned);
            },
            Some("user.message") => title = text::typed(&text::content(&data["content"])),
            _ => {},
        }
        if title.is_some() {
            break;
        }
    }
    let tail = text::tail(&one.path).ok()?;
    let reply = text::lines(&tail)
        .rev()
        .filter(|line| line["type"] == "assistant.message")
        .find_map(|line| text::shown(&text::content(&line["data"]["content"])));
    Some(Chat {
        session: session?,
        cwd: cwd?,
        title: title?,
        reply,
    })
}
