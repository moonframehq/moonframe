//! The `past` native provider: the chats the user had with agents outside
//! this app (Claude Code, Codex, Copilot, Gemini, OpenCode, Pi), so it can
//! offer to carry one on, and copy those of their other computers. It only reads, with the user's access, what those
//! agents keep on this computer.
//!
//! Publishes `app.past = { apps = { { id, name } }, elsewhere }`: the agents that
//! have chats here, and how many other computers could be asked for theirs. Finding that out opens none of them, so an app can ask the
//! user before any title is read. [`latest`], which tells a new app the agents
//! used last, opens some, and keeps no title nor anything said. `id` is the agent's name for the `chat`
//! provider. It looks as it starts, at each `list`, and when sent `{ look =
//! true }`. A `find` with `watch = true` also watches local transcripts,
//! sending `"past-changed"` privately to that caller on the next local or copied change.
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
//! Another computer is reached on request or while its live sync is enabled:
//! - `{ hosts = true, watch? }` (watch sends `{ refresh = true }` once on change): `{ hosts = { { id, name, state, chats?, agents?, at?,
//!   age?, error? } } }`, the computers saved in Sheprd, those the user's SSH
//!   configuration names, and those of `[settings] machines`. `state` is `"new"`,
//!   `"copying"` or `"copied"`. That computer needs Python 3;
//! - `{ import = id }` copies the last year's from one, in place of the copy
//!   before; answered as `hosts` is, once it is done;
//! - `{ sync = id, on = true | false }` enables or stops live updates;
//! - `{ forget = id }` stops sync and deletes the copy.
//!
//! `find`, `count`, `read` and `gather` then go through those chats too, and a
//! row has `host`, its computer's name, and `computer`, which tells it from the
//! others: a chat may be on two. `read = { app, session, computer }` reads that
//! one, and its id for `count`, and in what `gather` tells, is
//! `<app>@<computer>:<session>`. `list` and `carry_on` do not.
//! `[settings] elsewhere = true` turns on all but the `machines`.
//!
//! Local transcripts are read in place. The agents' files are never changed.
//!
//! Only the mods in `[settings] readers`, and the `components`, each drawn by
//! the mod before its `/`, are answered: titles and folders say much about a
//! user, and an app may run mods an agent wrote. Reading happens
//! on a thread of its own, which sleeps until asked; of the questions one mod
//! has waiting, it answers the last, but for `count`.

// keep-sorted start
mod apps;
mod elsewhere;
mod find;
mod gather;
mod latest;
mod list;
mod repo;
mod text;
mod watch;
// keep-sorted end

pub use {
    latest::latest,
    text::{content, typed},
};

use {
    elsewhere::{CopyError, Elsewhere},
    find::{Count, Find, Step},
    gather::Gather,
    list::{Ask, List},
    moonframe_core::Data,
    moonframe_packages::paths,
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
        time::Instant,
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
    "carry_on", "count", "find", "forget", "gather", "hosts", "import", "list", "read", "stop",
    "sync",
    // keep-sorted end
];

/// Who carries a chat on: the shell starts agents, and no window may.
const SHELL: &str = "shell";

/// Who has chats copied from other computers, or deletes a copy.
const COPIES: &[&str] = &["forget", "hosts", "import", "sync"];

#[derive(Clone)]
enum CopyRequest {
    Manual(Question),
    Scheduled(i64),
}

/// What the thread that reads hears.
enum Heard {
    // keep-sorted start
    Asked(Question),
    /// A transcript changed. Rebuild watches if a source folder came or went.
    Changed(bool),
    Copied(String, CopyRequest, Result<(), CopyError>),
    Remote(elsewhere::Notice),
    Shared,
    Stop,
    // keep-sorted end
}

#[derive(Clone)]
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
    inbox: Option<Sender<Heard>>,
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

    /// Where the chats of other computers are copied to: one folder for all of
    /// the user's apps, as with memories.
    fn copies(&self) -> PathBuf {
        #[cfg(test)]
        if let Some(home) = &self.home {
            return home.join("copies");
        }
        paths::state_dir()
            .with_file_name("moonframe")
            .join("past-elsewhere")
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
        let (inbox, heard) = mpsc::channel();
        let reader = Reader {
            elsewhere: Elsewhere::new(self.copies(), &to_json(host.settings())),
            host: host.clone(),
            inbox: inbox.clone(),
            list,
            stopped: Arc::clone(&self.stopped),
            listeners: watch::Listeners::default(),
            next_sync: None,
            told: Value::Null,
            works: VecDeque::new(),
        };
        thread::Builder::new()
            .name("past".to_owned())
            .spawn(move || reader.serve(&heard))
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
        // A component is drawn in windows agents wrote: it reads, no more.
        let reads = action.is_none_or(|action| !COPIES.contains(&action));
        if !self.readers.allows(from) && !(reads && self.components.allows(from)) {
            if action.is_some() {
                let why =
                    "providers/past lists neither this mod in `readers` nor it in `components`";
                host.send(from, answer(&message, Err(why.to_owned())));
            }
            return;
        }
        if let Some(inbox) = &self.inbox {
            let _ = inbox.send(Heard::Asked(Question {
                origin: host.origin(),
                from: from.to_owned(),
                message,
            }));
        }
    }
}

impl Drop for Past {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(inbox) = &self.inbox {
            let _ = inbox.send(Heard::Stop);
        }
    }
}

/// The thread that reads, and what it holds.
struct Reader {
    // keep-sorted start
    elsewhere: Elsewhere,
    host: Handle,
    inbox: Sender<Heard>,
    list: List,
    listeners: watch::Listeners,
    next_sync: Option<Instant>,
    stopped: Arc<AtomicBool>,
    /// What was published last.
    told: Value,
    works: VecDeque<Work>,
    // keep-sorted end
}

impl Reader {
    fn serve(mut self, heard: &Receiver<Heard>) {
        let mut watcher = None;
        let mut release = None;
        let _shared = self.elsewhere.watch(self.inbox.clone());
        self.elsewhere.changes();
        self.list.copy(self.elsewhere.roots());
        self.schedule();
        self.publish();
        loop {
            if release.is_some_and(|at| at <= Instant::now()) {
                watcher = None;
                release = None;
            }
            if self.next_sync.is_some_and(|at| at <= Instant::now()) {
                self.schedule();
            }
            // Sleeps unless something is left to look through.
            let mut all: Vec<Heard> = heard.try_iter().collect();
            if self.works.is_empty() && all.is_empty() {
                let first = if let Some(at) = self.next_sync.into_iter().chain(release).min() {
                    match heard.recv_timeout(at.saturating_duration_since(Instant::now())) {
                        Ok(event) => event,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                } else if let Ok(event) = heard.recv() {
                    event
                } else {
                    return;
                };
                all.push(first);
                all.extend(heard.try_iter());
            }
            if self.list.stopped() {
                return;
            }
            let mut waiting = Vec::new();
            let asked = !all.is_empty();
            for one in all {
                match one {
                    Heard::Asked(question) => {
                        if watcher.is_none()
                            && question.message["watch"] == true
                            && question.action() == Some("find")
                        {
                            watcher = self.list.watch(self.inbox.clone());
                        }
                        self.listeners.register(&question);
                        waiting.push(question);
                    },
                    Heard::Changed(rebuild) => {
                        if rebuild {
                            // The next watched query reinstalls the roots before scanning.
                            watcher = None;
                        }
                        self.listeners.chats(&self.host);
                    },
                    Heard::Remote(notice) => {
                        let Some((id, result)) = self.elsewhere.notice(notice) else {
                            continue;
                        };
                        match result {
                            Ok(()) => {
                                if let Some(version) = self.elsewhere.version(&id) {
                                    self.import(&id, CopyRequest::Scheduled(version));
                                }
                            },
                            Err(why) => {
                                self.elsewhere.ended(&id, &Err(why.into()));
                                self.refresh_copies(true);
                            },
                        }
                    },
                    Heard::Shared => self.refresh_copies(false),
                    Heard::Copied(id, question, how) => {
                        self.elsewhere.ended(&id, &how);
                        self.refresh_copies(true);
                        if let CopyRequest::Manual(question) = question {
                            reply(
                                &self.host,
                                &question,
                                how.map_err(CopyError::message)
                                    .map(|()| self.elsewhere.hosts()),
                            );
                        }
                    },
                    Heard::Stop => return,
                }
            }
            if asked {
                // An agent may have kept its first chat since.
                self.publish();
            }
            while !waiting.is_empty() {
                let question = waiting.remove(0);
                // Typing asks at each key: only the last one still matters. The
                // chats a `count` names are asked for once, so none is dropped,
                // nor is what is done rather than told.
                let action = question.action();
                let again = |later: &Question| {
                    !matches!(
                        action,
                        Some("carry_on" | "count" | "forget" | "import" | "sync")
                    ) && later.action() == action
                        && later.same_asker(&question)
                };
                if !waiting.iter().any(again) {
                    self.take(question);
                }
            }
            // Allow a visible window to renew its one-shot subscription without
            // installing thousands of recursive watches again after every write.
            if self.listeners.watching() || watcher.is_none() {
                release = None;
            } else if release.is_none() {
                release = Some(Instant::now() + std::time::Duration::from_secs(1));
            }
            // Each in turn, a chat at a time.
            if let Some(mut work) = self.works.pop_front() {
                let step = work.look.step(&mut self.list);
                if self.list.stopped() {
                    return;
                }
                if let Some(says) = step.says {
                    reply(&self.host, &work.question, Ok(says));
                }
                if !step.done {
                    self.works.push_back(work);
                }
            }
        }
    }

    /// Says which agents have chats here, and how many other computers there
    /// are: not which, as every mod hears it.
    fn publish(&mut self) {
        let now = json!({ "apps": self.list.apps(), "elsewhere": self.elsewhere.many() });
        if now != self.told {
            self.host.publish_json(&now);
            self.told = now;
        }
    }

    fn refresh_copies(&mut self, finished: bool) {
        let (chats, settings) = self.elsewhere.changes();
        if chats {
            self.list.copy(self.elsewhere.roots());
            self.listeners.chats(&self.host);
        }
        if chats || settings || finished {
            self.schedule();
            self.listeners.hosts(&self.host);
        }
    }

    fn schedule(&mut self) {
        self.next_sync = None;
        for (id, delay) in self.elsewhere.schedule() {
            let delay = if delay.is_zero() {
                let Err(why) = self.elsewhere.listen(&id, self.inbox.clone()) else {
                    continue;
                };
                self.elsewhere.ended(&id, &Err(why.into()));
                std::time::Duration::from_secs(60)
            } else {
                delay
            };
            let at = Instant::now() + delay;
            self.next_sync = Some(self.next_sync.map_or(at, |other| other.min(at)));
        }
    }

    fn import(&mut self, id: &str, question: CopyRequest) {
        let errand = match self.elsewhere.begin(id) {
            Ok(errand) => errand,
            Err(why) => {
                if let CopyRequest::Manual(question) = question {
                    reply(&self.host, &question, Err(why));
                } else {
                    let _ =
                        self.inbox
                            .send(Heard::Copied(id.to_owned(), question, Err(why.into())));
                }
                return;
            },
        };
        let (inbox, stopped) = (self.inbox.clone(), Arc::clone(&self.stopped));
        let id = errand.id.clone();
        // The question goes with it, and answers once it is done.
        let request = question.clone();
        let work = move || {
            let how = errand.run(&stopped, &question);
            let _ = inbox.send(Heard::Copied(errand.id.clone(), question, how));
        };
        let begun = thread::Builder::new()
            .name("past-copy".to_owned())
            .spawn(work);
        if let Err(error) = begun {
            let _ = self
                .inbox
                .send(Heard::Copied(id, request, Err(error.to_string().into())));
        }
    }

    /// Answers `question`, or adds it to the works.
    fn take(&mut self, question: Question) {
        if matches!(
            question.action(),
            Some("count" | "find" | "gather" | "read")
        ) {
            // Another of the user's apps may have copied some since.
            self.list.copy(self.elsewhere.roots());
        }
        let host = &self.host;
        let list = &mut self.list;
        let works = &mut self.works;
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
        works.retain(|work| {
            work.question.action() != replaced || !work.question.same_asker(&question)
        });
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
            Some("hosts") => return reply(host, &question, Ok(self.elsewhere.hosts())),
            Some("import") => {
                let id = message["import"].as_str().unwrap_or_default().to_owned();
                return self.import(&id, CopyRequest::Manual(question));
            },
            Some("sync") => {
                let id = message["sync"].as_str().unwrap_or_default();
                let result = self.elsewhere.sync(id, message["on"] == true);
                self.refresh_copies(false);
                return reply(
                    &self.host,
                    &question,
                    result.map(|()| self.elsewhere.hosts()),
                );
            },
            Some("forget") => {
                let id = message["forget"].as_str().unwrap_or_default();
                let how = self.elsewhere.forget(id);
                self.refresh_copies(false);
                return reply(&self.host, &question, how.map(|()| self.elsewhere.hosts()));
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
                if app.contains('@') || !text("computer").is_empty() {
                    let why = "This chat was had on another computer: go on with it there.";
                    return reply(host, &question, Err(why.to_owned()));
                }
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
