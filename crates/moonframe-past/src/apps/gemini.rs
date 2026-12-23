//! Gemini: `tmp/<project>/chats/session-<time>-<id>.jsonl`, or one `.json`
//! before that, with the project's folder in `tmp/<project>/.project_root`.

use {
    super::{App, Chat, Found, files},
    crate::text,
    serde::Deserialize,
    serde_json::Value,
    std::{fs, path::Path},
};

pub(super) fn find(dir: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    for project in fs::read_dir(dir).into_iter().flatten().flatten() {
        found.extend(files(
            App::Gemini,
            &project.path().join("chats"),
            0,
            &|name| {
                name.starts_with("session-")
                    && (name.ends_with(".jsonl") || name.ends_with(".json"))
            },
        ));
    }
    found
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let project = one.path.parent()?.parent()?;
    let cwd = fs::read_to_string(project.join(".project_root")).ok()?;
    let (session, title, reply) = if one.path.extension()? == "json" {
        whole(&one.path)?
    } else {
        lines(&one.path)?
    };
    Some(Chat {
        session,
        cwd: cwd.trim().to_owned(),
        title,
        reply,
    })
}

/// The older file: one value, however long, of which only what was said is
/// kept as it is read.
#[derive(Deserialize)]
struct Whole {
    #[serde(rename = "sessionId")]
    session: String,
    kind: Option<String>,
    #[serde(default)]
    messages: Vec<Message>,
}

#[derive(Deserialize)]
struct Message {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    content: Value,
}

type Read = (String, String, Option<String>);

fn whole(path: &Path) -> Option<Read> {
    let whole: Whole = serde_json::from_reader(text::whole(path).ok()?).ok()?;
    if whole.kind.as_deref() == Some("subagent") {
        return None;
    }
    let said = |kind: &'static str| {
        let messages = whole.messages.iter();
        messages
            .filter(move |message| message.kind == kind)
            .map(|message| text::content(&message.content))
    };
    let title = said("user").find_map(|said| text::typed(&said))?;
    let reply = said("gemini").rev().find_map(|said| text::shown(&said));
    Some((whole.session, title, reply))
}

fn lines(path: &Path) -> Option<Read> {
    let mut lines = text::begins(path).ok()?;
    let first = lines.next()?;
    if first["kind"] == "subagent" {
        return None;
    }
    let title = lines.find_map(|line| {
        messages(&line)
            .filter(|message| message["type"] == "user")
            .find_map(|message| text::typed(&text::content(&message["content"])))
    })?;
    let reply = text::lines(&text::tail(path).ok()?).rev().find_map(|line| {
        messages(&line)
            .filter(|message| message["type"] == "gemini")
            .filter_map(|message| text::shown(&text::content(&message["content"])))
            .last()
    });
    Some((first["sessionId"].as_str()?.to_owned(), title, reply))
}

/// The messages of a line: itself, or those in a list it sets.
fn messages(line: &Value) -> impl Iterator<Item = &Value> {
    let set = line["$set"]["messages"].as_array();
    set.into_iter().flatten().chain(std::iter::once(line))
}
