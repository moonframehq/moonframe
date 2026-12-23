//! The `past` native provider: the chats the user had with agents outside
//! this app (Claude Code, Codex, Copilot, Gemini, OpenCode, Pi), so it can
//! offer to carry one on. It only reads, with the user's access, what those
//! agents keep on this computer.
//!
//! Publishes `app.past = { apps = { { id, name } } }`: the agents that have
//! chats here. Finding that out opens none of them, so an app can ask the
//! user before any title is read. `id` is the agent's name for the `chat`
//! provider.
//!
//! `{ list = true, app?, search?, limit?, id? }` answers `{ reply = id, action
//! = "list", ok, rows, more }`, newest first. A row is `{ app, name, session,
//! cwd, project, title, reply?, updated, age, gone? }`: `{ start = app, load =
//! session, cwd = cwd }` to the `chat` provider carries it on, unless its
//! folder is `gone`. `search` looks in titles and projects, `limit` is
//! [`LIMIT`] unless asked, and `more` says older ones were left out.
//!
//! Only the mods in `[settings] readers` are answered: titles and folders say
//! much about a user, and an app may run mods an agent wrote. Reading happens
//! on a thread of its own, which sleeps until asked; of the questions one mod
//! has waiting, it answers the last.

// keep-sorted start
mod apps;
mod list;
mod text;
// keep-sorted end

use {
    list::{Ask, List},
    moonframe_core::Data,
    moonframe_providers::{Handle, Native, Origin, to_json},
    serde_json::{Value, json},
    std::{
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, Receiver, Sender},
        },
        thread,
    },
};

/// The rows answered unless asked otherwise, and the most that may be asked.
const LIMIT: usize = 60;
const MOST: usize = 300;

pub fn native() -> Box<dyn Native> {
    Box::new(Past::default())
}

struct Question {
    origin: Origin,
    from: String,
    message: Value,
}

#[derive(Default)]
struct Past {
    readers: Vec<String>,
    inbox: Option<Sender<Question>>,
    /// Set as the provider goes, so a long look stops.
    stopped: Arc<AtomicBool>,
    /// The home folder, instead of the user's: for tests.
    #[cfg(test)]
    home: Option<PathBuf>,
}

impl Past {
    fn home(&self) -> Option<PathBuf> {
        #[cfg(test)]
        if self.home.is_some() {
            return self.home.clone();
        }
        std::env::home_dir()
    }
}

impl Native for Past {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.readers = readers(host.settings());
        let home = self
            .home()
            .ok_or_else(|| "there is no home folder".to_owned())?;
        let list = List::new(apps::roots(&home), Arc::clone(&self.stopped));
        let (inbox, questions) = mpsc::channel();
        let host = host.clone();
        thread::Builder::new()
            .name("past".to_owned())
            .spawn(move || serve(&host, &questions, list))
            .map_err(|error| error.to_string())?;
        self.inbox = Some(inbox);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if message.get("list") != Some(&Data::Bool(true)) {
            return;
        }
        let message = to_json(&message);
        if !may_read(&self.readers, from) {
            let why = "providers/past's `readers` does not list this mod";
            host.send(from, answer(&message, Err(why.to_owned())));
            return;
        }
        if let Some(inbox) = &self.inbox {
            let _ = inbox.send(Question {
                origin: host.origin(),
                from: from.to_owned(),
                message,
            });
        }
    }
}

impl Drop for Past {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

fn serve(host: &Handle, questions: &Receiver<Question>, mut list: List) {
    host.publish_json(&json!({ "apps": list.apps() }));
    while let Ok(first) = questions.recv() {
        let waiting: Vec<_> = std::iter::once(first).chain(questions.try_iter()).collect();
        for (at, question) in waiting.iter().enumerate() {
            // Typing asks at each key: only the last one still matters.
            let asker = (question.origin, &question.from);
            if waiting[at + 1..]
                .iter()
                .any(|later| (later.origin, &later.from) == asker)
            {
                continue;
            }
            let Some(found) = list.answer(&Ask::read(&question.message)) else {
                return; // Stopped.
            };
            let reply = answer(&question.message, Ok(found));
            host.send_to_origin(question.origin, &question.from, reply);
        }
    }
}

/// The names under `readers` in the settings.
fn readers(settings: &Data) -> Vec<String> {
    match settings.get("readers") {
        Some(Data::List(names)) => names
            .iter()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether the mod `from` is one of `readers`, itself or a component it
/// draws (`shell/past-chats#list`). An external entry (`acme:shell`) is not.
fn may_read(readers: &[String], from: &str) -> bool {
    let owner = from.split(['/', '#']).next().unwrap_or(from);
    readers.iter().any(|reader| reader == owner)
}

fn answer(message: &Value, found: Result<Value, String>) -> Data {
    let mut reply = json!({
        "reply": message.get("id").and_then(Value::as_str).unwrap_or("list"),
        "action": "list",
        "ok": found.is_ok(),
    });
    match found {
        Ok(found) => {
            if let (Some(reply), Value::Object(found)) = (reply.as_object_mut(), found) {
                reply.extend(found);
            }
        },
        Err(error) => reply["error"] = Value::String(error),
    }
    moonframe_providers::from_json(&reply).unwrap_or(Data::Nil)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
