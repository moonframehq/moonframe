//! `[settings] history = true`: every chat stays, with what was said in it,
//! in a database beside the chats' records (`<profile>.sqlite`), until the
//! user deletes it. `app.chat.chats` is then only what is loaded, at most
//! `keep` beside those that run, and the rest is asked for:
//! - `{ history = "recent" | "favorites" | <folder>, after?, limit? }` for a
//!   page of chats, newest first, with `days = 7` or `from` and `to` those of
//!   some days ([`span`]), and `{ search = text, folder?, .. }` for those in
//!   which it was said, with the same days, `after` and `limit`;
//! - `{ read_chat = chat, words?, at? }` for a page of what was said in one
//!   (moonframe-providers' `said`);
//! - `{ open_past = chat, wake? }` loads one, as `focus` shows one that is;
//! - `{ viewing = chat | false, open?, beside?, tabs? }` says what the user sees in the
//!   window, which is read, `beside` the chats that show next to it, and
//!   `open` the chat, or list of chats, it has open, also behind another window
//!   or a list, where they are not read, and `tabs` those it has open and does
//!   not draw: none of them is deleted for being old;
//! - `about_chat` and `rename_chat`, as `names` has them;
//! - `read`, `move`, `new_folder`, `rename_folder`, `delete_folder` and
//!   `keep_chats`, as `folders` and `retention` have them. With a `chat`,
//!   `new_folder` puts it in the folder it makes.
//!
//! The components `[settings] components` names, each `<mod>/<component>` and
//! drawn by that mod itself, may send [`READS`] too: a window an agent wrote
//! can show the user their chats, and is told nothing of them.
//!
//! `app.chat.history` counts them, and its `revision` changes when a page may
//! be out of date. History and search pages carry a `deletions` counter so
//! readers know when to refresh older pages as well as the newest.
//! What was said is kept as a turn ends, never as it streams.
//! A chat the app runs for itself, among the user's files over it but outside
//! `[settings] cwd`, is no part of it.
//!
//! One thread has the database, so nothing here waits on a disk but that.

// keep-sorted start
mod claude;
mod day;
mod db;
mod folders;
mod names;
mod pages;
mod past;
mod retention;
mod said;
mod save;
mod span;
mod words;
mod worker;
// keep-sorted end

pub(crate) use past::Past;

use {
    crate::{Chat, Chats, State, lock, now_ms, place, recording},
    chrono::Local,
    db::{Db, Record},
    herdr_chat_protocol::{Change, EntryKind, ServerMessage, Transcript},
    moonframe_providers::{Handle, Origin},
    past::Stands,
    said::Said,
    save::{When, Words},
    serde_json::{Value, json},
    std::{
        collections::{HashMap, HashSet},
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, Sender},
        },
        thread::{self, JoinHandle},
        time::{Duration, Instant},
    },
};

/// How long the app waits, as it closes, for the last words to be kept.
const LAST: Duration = Duration::from_millis(1500);

/// The messages the database's thread answers.
const ASKED: &[&str] = &[
    // keep-sorted start
    "about_chat",
    "delete_folder",
    "history",
    "keep_chats",
    "move",
    "new_folder",
    "open_past",
    "read",
    "read_chat",
    "rename_chat",
    "rename_folder",
    "search",
    // keep-sorted end
];

/// Those that only read.
pub(crate) const READS: &[&str] = &["history", "read_chat", "search"];

/// What the database's thread is asked to do.
enum Job {
    // keep-sorted start
    Ask(Ask),
    /// Another day began.
    Day,
    /// The user closed this chat; who did hears whether it is gone.
    Delete(String, Option<Ask>),
    /// Bring back what was said in a chat that is loaded.
    Fill(String),
    /// The chats of the last launch are all told.
    Launch,
    /// Load this chat, which no window asked for.
    Load(String),
    Records(Vec<Record>),
    Save(Box<Words>),
    /// This chat is shown to the user.
    Seen(String),
    /// A chat's agent began to work, or stopped.
    Working,
    // keep-sorted end
}

/// A mod's message, and whom to answer.
pub(crate) struct Ask {
    from: Origin,
    to: String,
    owner: String,
    action: &'static str,
    message: Value,
}

impl Ask {
    /// `message` of the mod `owner`, sent by `from` in the window `host` is
    /// handling now.
    pub(crate) fn of(
        host: &Handle,
        (from, owner): (&str, &str),
        action: &'static str,
        message: &Value,
    ) -> Self {
        Self {
            from: host.origin(),
            to: from.to_owned(),
            owner: owner.to_owned(),
            action,
            message: message.clone(),
        }
    }

    fn answer(&self, host: &Handle, result: Result<Value, String>) {
        let mut answer = result.unwrap_or_else(|error| json!({ "ok": false, "error": error }));
        if answer.get("ok").is_none() {
            answer["ok"] = json!(true);
        }
        answer["action"] = json!(self.action);
        let reply = self.message.get("id").cloned();
        answer["reply"] = reply.unwrap_or_else(|| json!(self.action));
        if let Ok(data) = moonframe_providers::from_json(&answer) {
            host.send_to_origin(self.from, &self.to, data);
        }
    }
}

/// What came of loading a chat no window asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Loaded {
    /// It may be there: the history could not be read.
    Failed,
    /// There is none, as of one deleted.
    Gone,
    Here,
}

/// A chat to start again now that it is loaded.
struct Wake {
    owner: String,
    chat: String,
}

/// The most chats taken as seen, or open, beside the one viewed.
const MAX_BESIDE: usize = 8;

#[derive(Default)]
pub(crate) struct History {
    /// None without a history.
    jobs: Option<Sender<Job>>,
    /// The app keeps one, whether or not it could be opened.
    wanted: bool,
    /// `app.chat.history`.
    pub(crate) shared: Value,
    /// What the user sees in each window.
    viewing: Vec<((Origin, String), String)>,
    reports_visibility: bool,
    /// What each has open, seen or not.
    open: Vec<((Origin, String), String)>,
    /// What each has open without drawing what is said in it.
    tabs: Vec<((Origin, String), String)>,
    /// Chats whose turn ended while no window showed them, until one does:
    /// `unread` in `app.chat`. Not kept across launches.
    unseen: Vec<String>,
    /// The day the pages' headings are for.
    day: i32,
    wakes: Vec<Wake>,
    /// Chats asked for with [`Self::load`], once looked for: those loaded stay
    /// so while they are here.
    pub(crate) loaded: Vec<(String, Loaded)>,
    /// `[settings] keep`.
    keep: Option<usize>,
    /// The user's folder over the app, and in it the one its chats work in,
    /// where `[settings] cwd` names one.
    places: Option<(PathBuf, PathBuf)>,
    /// The database takes nothing at the moment.
    failing: bool,
    /// Later than the time in the id of any chat the history had at launch.
    pub(crate) ids_from: u64,
    /// What was said in the chats shown at the last launch, until they are
    /// back.
    ahead: Vec<(String, Vec<Said>)>,
    /// The names the user gave chats, until those of the last launch are back.
    names: HashMap<String, String>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl History {
    pub(crate) fn on(&self) -> bool {
        self.jobs.is_some()
    }

    /// Whether an ended chat is safe with it, to leave memory.
    pub(crate) fn holds(&self) -> bool {
        self.on() && !self.failing
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }

    /// There should be one and there is none: which chats exist is not known.
    pub(crate) fn is_missing(&self) -> bool {
        self.wanted && !self.on()
    }

    /// Has `ask` answered from the database's thread.
    pub(crate) fn ask(&self, ask: Ask) {
        self.send(Job::Ask(ask));
    }

    /// Has the chat `id` loaded, with none shown; [`Self::loaded`] then says so.
    pub(crate) fn load(&self, id: &str) {
        self.send(Job::Load(id.to_owned()));
    }

    /// The mod of a window shows these `chats` now, and no other.
    fn view(&mut self, window: (Origin, String), chats: impl IntoIterator<Item: AsRef<str>>) {
        self.reports_visibility = true;
        self.viewing.retain(|(at, _)| *at != window);
        for id in chats {
            let id = id.as_ref();
            self.viewing.push((window.clone(), id.to_owned()));
            self.unseen.retain(|unseen| unseen != id);
            self.send(Job::Seen(id.to_owned()));
        }
    }

    /// Whether the turn of the chat `id` ended while nobody looked, and
    /// nobody looked since.
    pub(crate) fn unread(&self, id: &str) -> bool {
        self.unseen.iter().any(|unseen| unseen == id)
    }

    /// Read or unread as the user says: `{ read = id, on? }`, or all read
    /// with `{ read = true }`.
    fn mark(&mut self, named: Option<&str>, message: &Value) {
        match named {
            Some(id) if message.get("on") == Some(&Value::Bool(false)) => {
                if !self.unread(id) {
                    self.unseen.push(id.to_owned());
                }
            },
            Some(id) => self.unseen.retain(|unseen| unseen != id),
            None if message.get("read") == Some(&Value::Bool(true)) => self.unseen.clear(),
            None => {},
        }
    }

    /// The chat `id` finished a turn: unread unless a window shows it.
    fn finished(&mut self, id: &str) {
        if !self.sees(id) && !self.unread(id) {
            self.unseen.push(id.to_owned());
        }
    }

    /// A window closed, so it shows nothing, whichever mod said it did.
    pub(crate) fn closed(&mut self, window: Origin) {
        self.viewing.retain(|((at, _), _)| *at != window);
        self.open.retain(|((at, _), _)| *at != window);
        self.tabs.retain(|((at, _), _)| *at != window);
    }

    /// The mod of a window has these `chats` open now, and no other, `tabs`
    /// without drawing them.
    fn opens<'a>(
        &mut self,
        window: &(Origin, String),
        chats: impl Iterator<Item = &'a str>,
        tabs: impl Iterator<Item = &'a str>,
    ) {
        let of = |id: &str| (window.clone(), id.to_owned());
        self.open.retain(|(at, _)| at != window);
        self.open.extend(chats.map(of));
        self.tabs.retain(|(at, _)| at != window);
        self.tabs.extend(tabs.map(of));
    }

    /// Whether the user sees the chat `id` in a window.
    pub(crate) fn sees(&self, id: &str) -> bool {
        self.viewing.iter().any(|(_, chat)| chat == id)
    }

    /// Simple reports the visible panes of each window. Older clients only
    /// send focus, so keep their fast path for the last focused chat.
    pub(crate) fn visible(&self, id: &str, shown: &crate::shown::Shown) -> bool {
        if self.reports_visibility {
            return self.sees(id);
        }
        shown.rank(id) == Some(0)
    }

    /// Whether a window draws the chat `id`, seen or not.
    pub(crate) fn is_drawn(&self, id: &str) -> bool {
        self.sees(id) || self.open.iter().any(|(_, chat)| chat == id)
    }

    /// Whether a window has the chat `id` open, if only as a tab.
    pub(crate) fn is_open(&self, id: &str) -> bool {
        self.is_drawn(id) || self.tabs.iter().any(|(_, chat)| chat == id)
    }

    /// Whether a chat in `cwd` is the app's own errand and not the user's: it
    /// works among the user's files over the app, but not where chats do.
    fn is_errand(&self, cwd: &str) -> bool {
        let cwd = Path::new(cwd);
        let places = self.places.as_ref();
        places.is_some_and(|(user, chats)| cwd.starts_with(user) && !cwd.starts_with(chats))
    }

    /// The chat `id`, closed, goes for good, and `ask` is answered then.
    pub(crate) fn forget(&self, id: &str, ask: Option<Ask>) {
        self.send(Job::Delete(id.to_owned(), ask));
    }
}

/// What a message of the chat program may mean for the history.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Told {
    // keep-sorted start
    /// The whole transcript.
    All,
    /// The start of a long chat was let go.
    Cut,
    Other,
    Prompt,
    TurnEnded,
    // keep-sorted end
}

impl Told {
    pub(crate) fn by(message: &ServerMessage) -> Self {
        match message {
            ServerMessage::Snapshot { .. } => Self::All,
            ServerMessage::Change {
                change: Change::Push { entry },
                ..
            } => match entry.kind {
                EntryKind::User { .. } => Self::Prompt,
                EntryKind::Turn(_) => Self::TurnEnded,
                _ => Self::Other,
            },
            ServerMessage::Change {
                change: Change::Truncate { .. },
                ..
            } => Self::Cut,
            _ => Self::Other,
        }
    }
}

/// The chat `id` was heard from, `told` being what: keeps what was said when
/// a prompt came or a turn ended, and nothing while an answer streams.
pub(crate) fn heard(state: &mut State, id: &str, told: Told) {
    if !state.history.on() {
        return;
    }
    let Some(chat) = state.chats.iter_mut().find(|chat| chat.id == id) else {
        return;
    };
    if state.history.is_errand(&chat.cwd) {
        return;
    }
    if matches!(told, Told::All | Told::Cut) {
        chat.told_again();
    }
    chat.draw();
    let Some(transcript) = chat.transcript.as_ref() else {
        return;
    };
    if chat.agent == recording::AGENT {
        return;
    }
    let stands = Stands::of(&transcript.status);
    let was = std::mem::replace(&mut chat.past.stands, stands);
    let when = match told {
        // An agent may be telling an old session, a message at a time.
        _ if stands == Stands::Starting => None,
        Told::All if stands == Stands::Working => Some(When::During),
        Told::All => Some(When::Told),
        _ if was == Stands::Starting => Some(When::Told),
        Told::Prompt => Some(When::During),
        Told::TurnEnded => Some(When::Finished),
        Told::Other if was == Stands::Working && stands != was => Some(When::Finished),
        Told::Other | Told::Cut => None,
    };
    let title = title(transcript);
    let named = title.is_some() && title != chat.past.title;
    if when == Some(When::Finished) {
        state.history.finished(id);
    }
    if when.is_some() || named {
        keep(state, id, when);
    }
    if (was == Stands::Working) != (stands == Stands::Working) {
        state.history.send(Job::Working);
    }
    // Asked for once what it told is kept, and never as an answer streams.
    if matches!(when, Some(When::Told | When::Finished)) && state.shown.rank(id).is_some() {
        state.fill(id);
    }
}

/// The program of the chat `id` ended, perhaps in the middle of a turn.
pub(crate) fn gone(state: &mut State, id: &str) {
    if let Some(chat) = state.chats.iter_mut().find(|chat| chat.id == id)
        && std::mem::replace(&mut chat.past.stands, Stands::Quiet) == Stands::Working
        && state.history.on()
    {
        keep(state, id, Some(When::Finished));
        state.history.send(Job::Working);
    }
}

/// Sends what was said in the chat `id` to be kept, or with no `when` only
/// what it is called.
fn keep(state: &mut State, id: &str, when: Option<When>) {
    let seen = state.history.sees(id);
    let Some(chat) = state.chats.iter_mut().find(|chat| chat.id == id) else {
        return;
    };
    let Some(transcript) = &chat.transcript else {
        return;
    };
    let title = title(transcript);
    if title.is_some() {
        chat.past.title.clone_from(&title);
    }
    let words = Words {
        said: when.map_or_else(Vec::new, |_| said::of(transcript)),
        record: Record::of(chat),
        title,
        when: when.unwrap_or(When::During),
        seen,
    };
    state.history.send(Job::Save(Box::new(words)));
}

/// What the agent calls its session, where it is no part of the app's brief.
fn title(transcript: &Transcript) -> Option<String> {
    let title = transcript.session.as_ref()?.title.as_deref()?;
    let title = moonframe_chat_view::unframe(title).1.lines().next()?.trim();
    (!title.is_empty() && !title.starts_with('<')).then(|| title.chars().take(200).collect())
}

impl Chats {
    /// Opens the history, before the chats of the last launch are attached
    /// to. Without it, chats work as in an app that keeps none. The folders
    /// its chats work in, or `None` when it can't be read.
    pub(crate) fn open_history(&mut self, host: &Handle, settings: &Value) -> Option<Vec<String>> {
        let Some(store) = &self.store else {
            return Some(Vec::new());
        };
        let mut state = lock(&self.state);
        state.history.wanted = true;
        let opened = Db::open(&crate::history_of(store))
            .and_then(|db| Ok((db.summary()?, db.cwds()?, db.ids_from()?, db)));
        let (summary, cwds, ids_from, db) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                tracing::warn!("chat: no history: {error}");
                state.history.shared = json!({
                    "revision": 0, "total": 0, "unread": 0, "folders": [],
                    "keep": { "days": 0, "favorites": true, "filed": true },
                    "error": error.to_string(),
                });
                return None;
            },
        };
        match db.names() {
            Ok(names) => state.history.names = names,
            Err(error) => tracing::warn!("chat: the names of chats are not read: {error}"),
        }
        // The app opens on these: read before anything is shared, so that its
        // first frame has them, whatever their agents take to start.
        for id in state.shown.ids().to_vec() {
            match db.said(&id) {
                Ok(words) => state.history.ahead.push((id, words)),
                Err(error) => tracing::warn!("chat: what was said is read later: {error}"),
            }
        }
        let (jobs, asked) = mpsc::channel();
        let worker = worker::Worker {
            db,
            shared: Arc::clone(&self.state),
            host: host.clone(),
            stop: Arc::clone(&state.history.stop),
            revision: now_ms(),
            deletions: 0,
            changed: false,
            purge: false,
            unkept: Vec::new(),
            unrecorded: None,
            undeleted: Vec::new(),
            deleted: HashSet::new(),
            unheard: Vec::new(),
        };
        state.history.shared = summary;
        state.history.ids_from = ids_from;
        state.history.shared["revision"] = json!(worker.revision);
        state.history.day = day::of(now_ms(), &Local);
        state.history.keep = self.keep;
        state.history.places = settings
            .get("cwd")
            .and_then(Value::as_str)
            .and_then(|cwd| place::over(cwd, &self.cwd))
            .map(|user| (user, self.cwd.clone()));
        let thread = thread::Builder::new()
            .name("chat-history".to_owned())
            .spawn(move || worker.run(&asked));
        match thread {
            Ok(thread) => {
                state.history.thread = Some(thread);
                state.history.jobs = Some(jobs);
            },
            Err(error) => tracing::warn!("chat: no history: {error}"),
        }
        Some(cwds)
    }

    /// The chats of the last launch are back.
    pub(crate) fn launched(&self) {
        let mut state = lock(&self.state);
        state.history.names = HashMap::new();
        state.keep_records();
        for chat in &state.chats {
            if state.history.is_errand(&chat.cwd) {
                state.history.forget(&chat.id, None);
            }
        }
        state.history.send(Job::Launch);
    }

    pub(crate) fn tick_history(&mut self, host: &Handle) {
        let wakes = {
            let mut state = lock(&self.state);
            if !state.history.on() {
                return;
            }
            let day = day::of(now_ms(), &Local);
            if std::mem::replace(&mut state.history.day, day) != day {
                state.history.send(Job::Day);
            }
            std::mem::take(&mut state.history.wakes)
        };
        for Wake { owner, chat } in wakes {
            self.wake(host, &owner, &chat);
        }
    }

    /// Whether the history answers `action` of `message`: all about chats it
    /// alone has, and about folders and pages.
    pub(crate) fn asks_history(&self, action: &str, message: &Value) -> bool {
        if ASKED.contains(&action) || action == "viewing" {
            return true;
        }
        let state = lock(&self.state);
        matches!(action, "favorite" | "close")
            && state.history.on()
            && message
                .get(action)
                .and_then(Value::as_str)
                .is_some_and(|id| state.chat(id).is_none())
    }

    /// Does `action`, sent by `from` of the mod `owner`, or has it answered.
    pub(crate) fn ask_history(
        &mut self,
        host: &Handle,
        (from, owner): (&str, &str),
        action: &'static str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let named = message.get(action).and_then(Value::as_str);
        let mut state = lock(&self.state);
        if action == "read" && named.is_none() {
            state.examples.read_all();
        }
        if !state.history.on() {
            return Err("this app keeps no history".to_owned());
        }
        if action == "read" {
            state.history.mark(named, message);
        }
        if action == "viewing" {
            let window = (host.origin(), from.to_owned());
            let open = message.get("open");
            let several = open.and_then(Value::as_array).into_iter().flatten();
            let open = open.into_iter().chain(several).filter_map(Value::as_str);
            let tabs = message.get("tabs").and_then(Value::as_array);
            let tabs = tabs.into_iter().flatten().filter_map(Value::as_str);
            let (open, tabs) = (open.take(MAX_BESIDE + 1), tabs.take(MAX_BESIDE));
            state.history.opens(&window, open, tabs);
            let beside = message.get("beside").and_then(Value::as_array);
            let beside = beside.into_iter().flatten().filter_map(Value::as_str);
            let chats = named.into_iter().chain(beside.take(MAX_BESIDE));
            state.history.view(window, chats);
            return Ok(Some(json!({})));
        }
        if action == "open_past"
            && let Some(id) = named
            && state.chats.iter().any(|chat| chat.id == id)
        {
            state.show(id);
            state.fill(id);
            drop(state);
            if message.get("wake") == Some(&Value::Bool(true)) {
                self.wake(host, owner, id);
            }
            return Ok(Some(json!({ "chat": id })));
        }
        let ask = Ask::of(host, (from, owner), action, message);
        state.history.send(Job::Ask(ask));
        // Answered from the history's own thread.
        Ok(None)
    }
}

impl State {
    /// A view shows the chat `id` now, and the next launch opens on it.
    pub(crate) fn show(&mut self, id: &str) {
        self.unsaved |= self.shown.show(id, |id| self.history.is_drawn(id));
    }

    /// A view shows the chat `id` next to the one shown last.
    pub(crate) fn show_beside(&mut self, id: &str) {
        let open = |id: &str| self.history.is_drawn(id);
        self.unsaved |= self.shown.show_beside(id, open);
    }

    /// Shows in `chat`, back from the last launch, what was read of it as the
    /// history opened.
    pub(crate) fn recall_ahead(&mut self, chat: &mut Chat) {
        chat.past.name = self.history.names.remove(&chat.id);
        let ahead = &mut self.history.ahead;
        if let Some(at) = ahead.iter().position(|(id, _)| *id == chat.id) {
            chat.recall(ahead.swap_remove(at).1);
        }
    }

    /// Has all that was said in the chat `id` shown, where its agent may tell
    /// less.
    pub(crate) fn fill(&self, id: &str) {
        let mut chats = self.chats.iter();
        if self.history.on() && chats.any(|chat| chat.id == id && !chat.past.whole) {
            self.history.send(Job::Fill(id.to_owned()));
        }
    }

    /// Keeps the chats' records, as they changed.
    pub(crate) fn keep_records(&self) {
        if !self.history.on() {
            return;
        }
        let kept = self.chats.iter();
        let kept = kept
            .filter(|chat| chat.agent != recording::AGENT && !self.history.is_errand(&chat.cwd));
        self.history
            .send(Job::Records(kept.map(Record::of).collect()));
    }

    /// The app closes: keeps what was said so far, and takes the history's
    /// thread, for [`finish`].
    pub(crate) fn close_history(&mut self) -> Option<JoinHandle<()>> {
        let working: Vec<String> = self
            .chats
            .iter()
            .filter(|chat| chat.past.stands == Stands::Working)
            .map(|chat| chat.id.clone())
            .collect();
        if self.history.on() {
            for id in working {
                keep(self, &id, Some(When::During));
            }
        }
        self.history.stop.store(true, Ordering::Relaxed);
        self.history.jobs = None;
        self.history.thread.take()
    }
}

/// Waits a moment for the history's thread, with no lock held.
pub(crate) fn finish(thread: JoinHandle<()>) {
    let deadline = Instant::now() + LAST;
    while !thread.is_finished() {
        if Instant::now() > deadline {
            tracing::warn!("chat: the history is still being written");
            return;
        }
        thread::sleep(Duration::from_millis(2));
    }
    let _ = thread.join();
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::print_stdout)]
mod bench;
