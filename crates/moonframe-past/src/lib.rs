//! The `past` native provider: the chats the user had with agents outside
//! this app (Claude Code, Codex, Copilot, Gemini, OpenCode, Pi), so it can
//! offer to carry one on. It only reads, with the user's access, what those
//! agents keep on this computer.
//!
//! Publishes `app.past = { apps = { { id, name } } }`: the agents that have
//! chats here. Finding that out opens none of them, so an app can ask the
//! user before any title is read. `id` is the agent's name for the `chat`
//! provider. It looks as it starts, at each `list`, and when sent `{ look =
//! true }`, never on a timer.
//!
//! `{ list = true, app?, search?, limit?, depth?, id? }` answers `{ reply = id,
//! action = "list", ok, rows, more, older }`, newest first. A row is `{ app, name, session,
//! cwd, project, title, reply?, updated, age, gone? }`: `{ start = app, load =
//! session, cwd = cwd }` to the `chat` provider carries it on, unless its
//! folder is `gone`. `search` looks in titles and projects, `limit` is
//! [`LIMIT`] unless asked, and `more` says the limit left some out. A search opens the
//! newest chats only; `older` says it stopped before the oldest, and a `depth`
//! of 2, 3 and so on goes further back.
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
    moonframe_providers::{Handle, Mods, Native, Origin, to_json},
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
    readers: Mods,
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
        self.readers = Mods::from_settings(host.settings(), "readers");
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
        let asks = |key: &str| message.get(key) == Some(&Data::Bool(true));
        let (list, look) = (asks("list"), asks("look"));
        if !list && !look {
            return;
        }
        let message = to_json(&message);
        if !self.readers.allows(from) {
            if !list {
                return;
            }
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
    let mut apps = list.apps();
    host.publish_json(&json!({ "apps": apps }));
    while let Ok(first) = questions.recv() {
        let waiting: Vec<_> = std::iter::once(first).chain(questions.try_iter()).collect();
        // An agent may have kept its first chat since.
        let now = list.apps();
        if now != apps {
            apps = now;
            host.publish_json(&json!({ "apps": apps }));
        }
        for (at, question) in waiting.iter().enumerate() {
            if question.message["list"] != true {
                continue;
            }
            // Typing asks at each key: only the last one still matters.
            let asker = (question.origin, &question.from);
            if waiting[at + 1..]
                .iter()
                .any(|later| later.message["list"] == true && (later.origin, &later.from) == asker)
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
