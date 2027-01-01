//! Gemini: `tmp/<project>/chats/session-<time>-<id>.jsonl`, or one `.json`
//! before that, with the project's folder in `tmp/<project>/.project_root`.

use {
    super::{App, Chat, Each, Found, Look, files},
    crate::text,
    serde::{
        Deserialize, Deserializer,
        de::{SeqAccess, Visitor},
    },
    serde_json::Value,
    std::{fmt, fs, path::Path},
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

pub(super) fn said(one: &Found, look: &Look, each: &mut Each<'_>) {
    let mut tell = |message: &Value| {
        let text = || text::content(&message["content"]);
        match message["type"].as_str() {
            Some("user") => each(true, &text()),
            Some("gemini") => each(false, &text()),
            _ => true,
        }
    };
    if one.path.extension().is_some_and(|kind| kind == "json") {
        let whole = text::whole(&one.path).ok();
        let whole: Option<Value> = whole.and_then(|file| serde_json::from_reader(file).ok());
        let whole = whole.unwrap_or_default();
        let mut all = whole["messages"].as_array().into_iter().flatten();
        all.all(&mut tell);
    } else {
        text::each(&one.path, look, |line| messages(line).all(&mut tell));
    }
}

/// The folder of the project `one` is kept under.
fn project(one: &Found) -> Option<String> {
    let project = one.path.parent()?.parent()?;
    let cwd = fs::read_to_string(project.join(".project_root")).ok()?;
    Some(cwd.trim().to_owned())
}

/// What the first line, or the whole of an older file, says of its chat.
#[derive(Deserialize)]
struct About {
    kind: Option<String>,
}

pub(super) fn cwd(one: &Found) -> Option<String> {
    let about: About = if one.path.extension()? == "json" {
        serde_json::from_reader(text::whole(&one.path).ok()?).ok()?
    } else {
        text::heads(&one.path).ok()?.next()?
    };
    if about.kind.as_deref() == Some("subagent") {
        return None;
    }
    project(one)
}

pub(super) fn read(one: &Found) -> Option<Chat> {
    let cwd = project(one)?;
    let (session, title, reply) = if one.path.extension()? == "json" {
        whole(&one.path)?
    } else {
        lines(&one.path)?
    };
    Some(Chat {
        session,
        cwd,
        title,
        reply,
    })
}

/// The older file: one value, however long.
#[derive(Deserialize)]
struct Whole {
    #[serde(rename = "sessionId")]
    session: String,
    kind: Option<String>,
    #[serde(default)]
    messages: Excerpts,
}

/// Two short texts out of the messages, each let go of once it is read: a
/// chat can be long, and only these are shown.
#[derive(Default)]
struct Excerpts {
    title: Option<String>,
    reply: Option<String>,
}

impl<'de> Deserialize<'de> for Excerpts {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Each;

        impl<'de> Visitor<'de> for Each {
            type Value = Excerpts;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list of messages")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut all: A) -> Result<Excerpts, A::Error> {
                let mut found = Excerpts::default();
                while let Some(message) = all.next_element::<Message>()? {
                    let said = || text::content(&message.content);
                    if message.kind == "user" && found.title.is_none() {
                        found.title = text::typed(&said());
                    } else if message.kind == "gemini" {
                        found.reply = text::shown(&said()).or(found.reply);
                    }
                }
                Ok(found)
            }
        }

        from.deserialize_seq(Each)
    }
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
    Some((whole.session, whole.messages.title?, whole.messages.reply))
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
