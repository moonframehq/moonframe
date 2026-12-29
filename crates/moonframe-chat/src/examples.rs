//! The example chats an app ships, `examples/<id>/` in its own folder: what
//! was said (`example.json`) and the window (`window/main.luau`), which runs
//! confined as one someone sent does (see `copies`). No agent runs for them.
//! - `{ show_example = id }` reads one and shares what was said in it;
//! - `{ read_examples = true }` reads them all;
//! - `{ hide_examples = bool }`.
//!
//! `app.chat.examples` is `{ hidden, unread, list }`, `list` in the app's
//! order: `{ id, title, kind, icon, reply, unread, following, picture, next =
//! { label, prompt, placeholder }, mod?, tries?, tried?, messages? }`, `messages` (`{ who, text }`)
//! for those shown since launch and `following` the id of the one after. Their
//! windows are the mods `received:example-<id>`, each there once it is shown,
//! so an app that shows none loads none. One that names a `mod` of the app
//! has that for its window instead, with all the app gives it, and no folder of
//! its own: it can show what is the user's. `tries` (`{ label, ask, answer, set }`)
//! are what may be said next, with what each sets in that window, and `tried`
//! which of them it is as at first.
//!
//! Which were read and whether they are hidden is kept beside the chats'
//! records, in `<profile>.examples.json`, by id: one a later version adds is
//! unread, and one it takes out and brings back is not.

use {
    moonframe_core::entries::Entries,
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::{
        collections::BTreeSet,
        fs,
        path::{Path, PathBuf},
    },
};

/// Where an app keeps them, in its own folder.
const FOLDER: &str = "examples";
/// What says a folder there is one.
const ABOUT: &str = "example.json";

#[derive(Default)]
pub(crate) struct Examples {
    /// In the app's order.
    all: Vec<Example>,
    kept: Kept,
    store: Option<PathBuf>,
    entries: Option<Entries>,
    /// Those shown since launch: their windows are in the app, and what was
    /// said in them is shared. None leaves, as another window may show it.
    shown: BTreeSet<String>,
}

struct Example {
    id: String,
    folder: PathBuf,
    about: About,
}

#[derive(Deserialize)]
struct About {
    #[serde(default)]
    order: i64,
    title: String,
    kind: String,
    icon: String,
    reply: String,
    next: Value,
    #[serde(default)]
    picture: Value,
    /// The app's own mod that is its window.
    #[serde(default, rename = "mod")]
    own: Option<String>,
    /// A mod whose plugin must be enabled for this example's window to run.
    #[serde(default)]
    needs: Option<String>,
    #[serde(default)]
    tries: Value,
    /// Which of them its window is as at first, from 1.
    #[serde(default)]
    tried: Value,
    /// How many of `steps` were said by the time its window was as it is.
    /// The others are how it could go on, which the window's `STEP` shows.
    shown: usize,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    ask: String,
    answer: String,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Kept {
    read: BTreeSet<String>,
    hidden: bool,
}

/// The app's folder of examples: the running app's own, which the host knows,
/// else the app the provider in `provider` is part of.
pub(crate) fn folder(provider: &Path) -> PathBuf {
    moonframe_providers::editable()
        .map(|editable| editable.app.join(FOLDER))
        .filter(|folder| folder.is_dir())
        .unwrap_or_else(|| provider.join("../..").join(FOLDER))
}

impl Examples {
    /// Those in `folder`, with what the user did with them from `store`.
    pub(crate) fn restore(folder: &Path, store: Option<PathBuf>, entries: Option<Entries>) -> Self {
        let mut all: Vec<Example> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let folder = entry.path();
                let about = fs::read(folder.join(ABOUT)).ok()?;
                let id = entry.file_name().into_string().ok()?;
                match serde_json::from_slice(&about) {
                    Ok(about) => Some(Example { id, folder, about }),
                    Err(error) => {
                        tracing::warn!("chat: the example `{id}` is left out: {error}");
                        None
                    },
                }
            })
            .collect();
        all.sort_by(|a, b| (a.about.order, &a.id).cmp(&(b.about.order, &b.id)));
        let kept = store
            .as_ref()
            .and_then(|store| fs::read(store).ok())
            .and_then(|kept| serde_json::from_slice(&kept).ok())
            .unwrap_or_default();
        Self {
            all,
            kept,
            store,
            entries,
            ..Self::default()
        }
    }

    /// `app.chat.examples`; nothing for an app without any.
    pub(crate) fn shared(&self) -> Value {
        if self.all.is_empty() {
            return Value::Null;
        }
        let unread = |example: &Example| !self.kept.read.contains(&example.id);
        let after = self.all.iter().cycle().skip(1);
        let list: Vec<Value> = self
            .all
            .iter()
            .zip(after)
            .map(|(example, following)| {
                let about = &example.about;
                let mut shared = json!({
                    "id": example.id, "title": about.title, "kind": about.kind,
                    "icon": about.icon, "reply": about.reply, "unread": unread(example),
                    "following": following.id, "picture": about.picture, "next": about.next,
                });
                if let Some(own) = &about.own {
                    shared["mod"] = json!(own);
                    shared["tries"] = about.tries.clone();
                    shared["tried"] = about.tried.clone();
                }
                if let Some(needs) = &about.needs {
                    shared["needs"] = json!(needs);
                }
                if self.shown.contains(&example.id) {
                    shared["messages"] = about.said();
                }
                shared
            })
            .collect();
        json!({
            "hidden": self.kept.hidden,
            "unread": self.all.iter().filter(|example| unread(example)).count(),
            "list": list,
        })
    }

    /// `{ show_example = id }`.
    fn show(&mut self, id: &str) -> Result<(), String> {
        // An id is never made into a path: it is one of those found.
        let example = self
            .all
            .iter()
            .find(|example| example.id == id)
            .ok_or("no such example")?;
        if let Some(entries) = &self.entries
            && !self.shown.contains(id)
            && example.about.own.is_none()
        {
            entries.add_received(&format!("example-{id}"), example.folder.join("window"))?;
        }
        self.shown.insert(id.to_owned());
        if self.kept.read.insert(id.to_owned()) {
            self.save();
        }
        Ok(())
    }

    /// Every example there is now is read.
    pub(crate) fn read_all(&mut self) {
        let before = self.kept.read.len();
        let all = self.all.iter().map(|example| example.id.clone());
        self.kept.read.extend(all);
        if self.kept.read.len() > before {
            self.save();
        }
    }

    /// Kept apart from the chats' own records, so an app that loses one
    /// still has the other.
    fn save(&self) {
        let Some(store) = &self.store else {
            return;
        };
        let written = serde_json::to_vec(&self.kept)
            .map_err(std::io::Error::other)
            .and_then(|kept| {
                if let Some(folder) = store.parent() {
                    fs::create_dir_all(folder)?;
                }
                let partial = store.with_extension("json.partial");
                fs::write(&partial, kept)?;
                fs::rename(&partial, store)
            });
        if let Err(error) = written {
            tracing::warn!("chat: which examples were read is not kept: {error}");
        }
    }

    /// Does the `action` of `message`.
    pub(crate) fn handle(
        &mut self,
        action: &str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let value = message.get(action);
        match action {
            "show_example" => {
                let id = value.and_then(Value::as_str);
                self.show(id.ok_or("`show_example` is an example's id")?)?;
            },
            "read_examples" => self.read_all(),
            _ => {
                let hidden = value.and_then(Value::as_bool);
                self.kept.hidden = hidden.ok_or("`hide_examples` is true or false")?;
                self.save();
            },
        }
        Ok(Some(json!({})))
    }
}

impl About {
    /// What was said, as `app.chat.copies` has it.
    fn said(&self) -> Value {
        self.steps
            .iter()
            .take(self.shown)
            .flat_map(|step| {
                [
                    json!({ "who": "user", "text": step.ask }),
                    json!({ "who": "agent", "text": step.answer }),
                ]
            })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
