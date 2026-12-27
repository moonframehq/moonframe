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
//! Every chat, wherever it was had, is looked through with:
//! - `{ find = true, id?, apps?, title?, project?, words?, days? | from?, to?, folders? }`,
//!   answered in parts, newest first: `{ reply, action = "find", ok, rows, looked,
//!   total, reached, reached_at, today, more, done }`, `rows` being those since
//!   the last part and `reached` how far back it got (`reached_at` as a row's
//!   `updated`). With `folders = true` a row has its `cwd`, and its project as
//!   `repo` and `repo_name`: its repository, whichever worktree it was had in,
//!   or both empty for none. `words` are looked for in all that was said, each somewhere in
//!   the chat, and a row then has `before`, `found` and `after`. Another `find` of the same mod ends it, as `{ stop = true }` does;
//! - `{ gather = { projects = { "<repo>", .. }, apps }, days? | after?, before?,
//!   skip?, every?, most? }`: what the user typed in the chats of those projects that
//!   sounds like how they want things, in parts, newest first: `{ chats = { { id,
//!   project, updated, lines } }, within, looked, total, now, early, full, done }`.
//!   `after`, `before` and `now` are Unix milliseconds, `skip` the ids of chats
//!   to pass over, and `most` bytes in all.
//!   With `every`, days, it answers `early` and nothing when `after` was less
//!   ago. `{ stop = "gather" }` ends it;
//! - `{ count = { "<app>:<session>", .. } }`, how many messages those have, told
//!   in parts as `{ counts, done }`. Another `count` of the same mod joins it,
//!   its chats first, and is what the parts from then on answer;
//! - `{ read = { app, session }, words?, at? }`, a page of what was said in one
//!   (moonframe-providers' `said`);
//! - `{ carry_on = { app, session } }` asks the app's shell to go on with one:
//!   it hears `{ carry_on = { app, session, cwd, title } }`.
//!
//! Nothing read is written anywhere, and the agents' files are never changed.
//!
//! Only the mods in `[settings] readers`, and the `components`, each drawn by
//! the mod before its `/`, are answered: titles and folders say much about a
//! user, and an app may run mods an agent wrote. Reading happens
//! on a thread of its own, which sleeps until asked; of the questions one mod
//! has waiting, it answers the last, but for `count`.

// keep-sorted start
mod apps;
mod find;
mod gather;
mod list;
mod repo;
mod text;
// keep-sorted end

pub use text::{content, typed};

use {
    find::{Count, Find, Step},
    gather::Gather,
    list::{Ask, List},
    moonframe_core::Data,
    moonframe_providers::{Components, Handle, Mods, Native, Origin, to_json},
    serde_json::{Value, json},
    std::{
        collections::VecDeque,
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

/// What may be asked, each with its answers' `action`.
const ASKED: &[&str] = &[
    // keep-sorted start
    "carry_on", "count", "find", "gather", "list", "read", "stop",
    // keep-sorted end
];

/// Who carries a chat on: the shell starts agents, and no window may.
const SHELL: &str = "shell";

struct Question {
    origin: Origin,
    from: String,
    message: Value,
}

impl Question {
    fn action(&self) -> Option<&'static str> {
        action(&self.message)
    }

    fn same_asker(&self, other: &Self) -> bool {
        self.origin == other.origin && self.from == other.from
    }
}

fn action(message: &Value) -> Option<&'static str> {
    let asked = |key: &&&str| message.get(**key).is_some_and(|value| *value != false);
    ASKED.iter().find(asked).copied()
}

/// A question that takes many steps.
struct Work {
    question: Question,
    look: Long,
}

enum Long {
    Count(Box<Count>),
    Find(Box<Find>),
    Gather(Box<Gather>),
}

impl Long {
    fn step(&mut self, list: &mut List) -> Step {
        match self {
            Self::Count(count) => count.step(list),
            Self::Find(find) => find.step(list),
            Self::Gather(gather) => gather.step(list),
        }
    }
}

#[derive(Default)]
struct Past {
    readers: Mods,
    components: Components,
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
        self.components = Components::from_settings(host.settings(), "components");
        let home = self
            .home()
            .ok_or_else(|| "there is no home folder".to_owned())?;
        let list = List::new(&home, Arc::clone(&self.stopped));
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
        let message = to_json(&message);
        let action = action(&message);
        if action.is_none() && message["look"] != true {
            return;
        }
        if !self.readers.allows(from) && !self.components.allows(from) {
            if action.is_some() {
                let why =
                    "providers/past lists neither this mod in `readers` nor it in `components`";
                host.send(from, answer(&message, Err(why.to_owned())));
            }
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
    let mut works: VecDeque<Work> = VecDeque::new();
    loop {
        // Sleeps unless something is left to look through.
        let mut waiting: Vec<Question> = questions.try_iter().collect();
        if works.is_empty() && waiting.is_empty() {
            let Ok(first) = questions.recv() else {
                return;
            };
            waiting.push(first);
            waiting.extend(questions.try_iter());
        }
        if list.stopped() {
            return;
        }
        if !waiting.is_empty() {
            // An agent may have kept its first chat since.
            let now = list.apps();
            if now != apps {
                apps = now;
                host.publish_json(&json!({ "apps": apps }));
            }
        }
        while !waiting.is_empty() {
            let question = waiting.remove(0);
            // Typing asks at each key: only the last one still matters. The
            // chats a `count` names are asked for once, so none is dropped.
            let action = question.action();
            let again = |later: &Question| {
                !matches!(action, Some("carry_on" | "count"))
                    && later.action() == action
                    && later.same_asker(&question)
            };
            if !waiting.iter().any(again) {
                take(host, question, &mut list, &mut works);
            }
        }
        // Each in turn, a chat at a time.
        if let Some(mut work) = works.pop_front() {
            let step = work.look.step(&mut list);
            if list.stopped() {
                return;
            }
            if let Some(says) = step.says {
                reply(host, &work.question, Ok(says));
            }
            if !step.done {
                works.push_back(work);
            }
        }
    }
}

/// Answers `question`, or adds it to `works`.
fn take(host: &Handle, question: Question, list: &mut List, works: &mut VecDeque<Work>) {
    let action = question.action();
    let replaced = match action {
        Some("stop") if question.message["stop"] == "gather" => Some("gather"),
        Some("stop") => Some("find"),
        _ => action,
    };
    if action == Some("count") {
        for work in works.iter_mut() {
            if let Long::Count(count) = &mut work.look
                && work.question.same_asker(&question)
            {
                count.add(&question.message);
                work.question = question;
                return;
            }
        }
    }
    works.retain(|work| work.question.action() != replaced || !work.question.same_asker(&question));
    let message = &question.message;
    let look = match action {
        Some("find") => match Find::new(message, list) {
            Ok(find) => Long::Find(Box::new(find)),
            Err(error) => return reply(host, &question, Err(error)),
        },
        Some("gather") => match Gather::new(message, list) {
            Ok(gather) => Long::Gather(Box::new(gather)),
            Err(error) => return reply(host, &question, Err(error)),
        },
        Some("count") => Long::Count(Box::new(Count::new(message, list))),
        Some("list") => {
            if let Some(found) = list.answer(&Ask::read(message)) {
                reply(host, &question, Ok(found));
            }
            return;
        },
        Some("read") => return reply(host, &question, list.read(message)),
        Some("carry_on") => {
            let text = |key: &str| message["carry_on"][key].as_str().unwrap_or_default();
            let (app, session) = (text("app"), text("session"));
            let found = list
                .one(app, session)
                .ok_or("This chat is no longer there.");
            let told = found.map(|(_, chat)| {
                let chat =
                    json!({ "app": app, "session": session, "cwd": chat.cwd, "title": chat.title });
                let ask = moonframe_providers::from_json(&json!({ "carry_on": chat }));
                host.send_to_origin(question.origin, SHELL, ask.unwrap_or(Data::Nil));
                json!({})
            });
            return reply(host, &question, told.map_err(str::to_owned));
        },
        _ => return,
    };
    works.push_back(Work { question, look });
}

fn reply(host: &Handle, question: &Question, found: Result<Value, String>) {
    let reply = answer(&question.message, found);
    host.send_to_origin(question.origin, &question.from, reply);
}

fn answer(message: &Value, found: Result<Value, String>) -> Data {
    let action = action(message).unwrap_or("list");
    let mut reply = json!({
        "reply": message.get("id").and_then(Value::as_str).unwrap_or(action),
        "action": action,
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
