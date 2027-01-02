//! The provider's state: the log, who reads it, whom the user is asked
//! about, and the page where they connect services. All on the provider's
//! own thread; a question waits for its answer on a thread of its own.

use {
    crate::{
        consent::{Consent, sender},
        engine::{Engine, Look},
        source::LOCAL,
        time,
        told::{self, Search},
    },
    moonframe_connections::{Act, Connection, Who},
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Origin, from_json},
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        collections::VecDeque,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
    },
};

/// Most views that hear of changes at once; the one that asked longest ago
/// gives way.
const MOST_READERS: usize = 32;

type Told = Result<String, String>;
/// Asks about a reader, unless that was settled before the user sees it.
pub(crate) type AskUser = Arc<dyn Fn(&Who, &Arc<AtomicBool>) -> Result<bool, String> + Send + Sync>;

/// What other threads have for the provider's.
pub(crate) enum Job {
    // keep-sorted start
    /// What the user does to a source in Settings.
    Act(String, Act, mpsc::Sender<Result<(), String>>),
    /// The user's answer to a question by its number, or why there is none.
    Answered(u64, Result<bool, String>),
    Disk(String, mpsc::Sender<Option<u64>>),
    /// Settings wants to show the sources.
    List(mpsc::Sender<Result<Vec<Connection>, String>>),
    /// An agent's question, and where its answer goes.
    Tool(Tool, mpsc::Sender<Told>),
    // keep-sorted end
}

#[derive(Debug, Deserialize)]
#[serde(tag = "tool", content = "args", rename_all = "snake_case")]
pub(crate) enum Tool {
    // keep-sorted start
    EventsRecent(Search),
    EventsStopSharing {},
    // keep-sorted end
}

/// A view that shows the log, and what it last heard of it.
struct Reader {
    from: String,
    origin: Origin,
    words: String,
    last: Option<Value>,
}

/// The page where the user connects services, while it is open.
struct Page {
    from: String,
    origin: Origin,
    /// The source whose address and secret it shows.
    setup: Option<String>,
    last: Option<Value>,
}

/// A question to the user about a reader.
struct Asked {
    number: u64,
    who: Who,
    /// Which reader it was as the user was asked.
    which: Option<String>,
    /// A yes no longer counts. The question may still be on the screen, and
    /// keeps its place until it is not, so that dialogs never stack.
    settled: Arc<AtomicBool>,
}

impl Asked {
    fn open(&self, who: &Who) -> bool {
        self.who == *who && !self.settled.load(Ordering::SeqCst)
    }
}

pub(crate) struct Desk {
    pub host: Handle,
    pub engine: Engine,
    pub consent: Consent,
    /// The mods the user connects services in.
    pub managers: Mods,
    pub jobs: mpsc::Sender<Job>,
    pub ask_user: AskUser,
    /// Takes back the questions that are settled.
    pub withdraw: Box<dyn Fn() + Send>,
    /// What Settings shows changed.
    pub tell: Box<dyn Fn() + Send>,
    readers: Vec<Reader>,
    pages: Vec<Page>,
    /// Agents' questions that wait for the user's answer.
    waiting: Vec<(Search, mpsc::Sender<Told>)>,
    /// Who the user is being asked about, then who is next.
    asking: VecDeque<Asked>,
    /// The last question's number.
    asked: u64,
    /// What Settings was last told of.
    listed: Vec<Connection>,
}

impl Desk {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        host: Handle,
        engine: Engine,
        consent: Consent,
        managers: Mods,
        jobs: mpsc::Sender<Job>,
        ask_user: AskUser,
        withdraw: Box<dyn Fn() + Send>,
        tell: Box<dyn Fn() + Send>,
    ) -> Self {
        Self {
            host,
            engine,
            consent,
            managers,
            jobs,
            ask_user,
            withdraw,
            tell,
            readers: Vec::new(),
            pages: Vec::new(),
            waiting: Vec::new(),
            asking: VecDeque::new(),
            asked: 0,
            listed: Vec::new(),
        }
    }

    pub fn take(&mut self, job: Job) {
        match job {
            Job::Act(id, act, reply) => {
                // Settings may have stopped waiting.
                let _ = reply.send(self.act(&id, act));
            },
            Job::Answered(number, answer) => self.answered(number, answer),
            Job::Disk(id, reply) => {
                let _ = reply.send(Some(self.engine.log.size(&id)));
            },
            Job::List(reply) => {
                let _ = reply.send(Ok(self.connections()));
            },
            Job::Tool(Tool::EventsRecent(search), reply) => self.tool(search, reply),
            Job::Tool(Tool::EventsStopSharing {}, reply) => {
                let told = self.consent.revoke(None);
                self.settle(None);
                self.shared();
                let _ = reply.send(told.map(|()| {
                    "No window or agent of this app can read the user's events now.".to_owned()
                }));
            },
        }
    }

    /// Does what is due, and tells everyone what changed.
    pub fn go_on(&mut self, now: u64) {
        self.engine.go_on(now);
        if !std::mem::take(&mut self.engine.changed) {
            return;
        }
        for at in 0..self.readers.len() {
            self.tell(at, now);
        }
        self.show_pages();
        let listed = self.connections();
        if listed != self.listed {
            self.listed = listed;
            (self.tell)();
        }
    }

    /// The provider is gone, so nobody hears an answer: what the user is
    /// asked goes too, and the agents that wait are told.
    pub fn stop(&mut self) {
        for asked in self.asking.drain(..) {
            asked.settled.store(true, Ordering::SeqCst);
        }
        (self.withdraw)();
        for (_, reply) in self.waiting.drain(..) {
            let _ = reply.send(Err("the events were just stopped: try again".to_owned()));
        }
    }

    fn connections(&self) -> Vec<Connection> {
        (self.engine.sources.iter())
            .map(|live| Connection {
                readers: self.consent.readers(&live.source.id),
                ..told::connection(&self.engine, live)
            })
            .collect()
    }

    fn act(&mut self, id: &str, act: Act) -> Result<(), String> {
        if !self.has(id) {
            return Err("this is not connected any more".to_owned());
        }
        match act {
            Act::Allow { who, allowed } => {
                let done = self.consent.turn(&who, id, allowed);
                self.shared();
                done
            },
            Act::Disconnect => self.remove(id),
            _ => Err("this can't be done here".to_owned()),
        }
    }

    fn has(&self, id: &str) -> bool {
        self.engine.sources.iter().any(|live| live.source.id == id)
    }

    fn remove(&mut self, id: &str) -> Result<(), String> {
        self.engine.remove(id);
        let last = self.engine.sources.is_empty();
        let done = self.consent.removed(id, last);
        if last {
            self.settle(None);
        }
        self.shared();
        done
    }

    /// Who may read what changed.
    fn shared(&mut self) {
        self.engine.changed = true;
    }

    /// A message of the mod `from`.
    pub fn heard(&mut self, from: &str, origin: Origin, message: &Value, now: u64) {
        if self.managers.allows(from) && self.managed(from, origin, message, now) {
            return;
        }
        let who = sender(from);
        if let Some(said) = message.get("say") {
            let Who::Part(name) = &who else {
                return;
            };
            if let Err(error) = self.engine.say(name, said, now) {
                tracing::warn!("events: what {name} said is not kept: {error}");
            }
            return;
        }
        let known = (self.readers.iter())
            .position(|reader| reader.from == from && reader.origin == origin)
            .map(|at| self.readers.remove(at));
        if message["leave"] == true {
            return;
        }
        if message["stop"] == true {
            self.readers.retain(|reader| sender(&reader.from) != who);
            if let Err(error) = self.consent.revoke(Some(&who)) {
                tracing::warn!("events: {error}");
            }
            self.settle(Some(&who));
            self.shared();
            return;
        }
        let words = match (&message["show"], &known) {
            (Value::Object(show), _) => {
                let words = show.get("words").and_then(Value::as_str);
                crate::source::short(words.unwrap_or_default(), 100)
            },
            (_, Some(known)) => known.words.clone(),
            _ => return,
        };
        if self.readers.len() >= MOST_READERS {
            self.readers.remove(0);
        }
        let shows = message["show"].is_object();
        self.readers.push(Reader {
            from: from.to_owned(),
            origin,
            words,
            // Shown anew, it is told again even what it heard before.
            last: known.filter(|_| !shows).and_then(|known| known.last),
        });
        if self.consent.allows(&who) {
            self.does(&who, message, now);
        } else if !self.engine.is_empty()
            && (message["again"] == true || !self.consent.refused(&who))
            && self.consent.may_ask(&who)
        {
            self.ask_about(who);
        }
        self.tell(self.readers.len() - 1, now);
    }

    /// What a reader the user allowed does to what it sees.
    fn does(&mut self, who: &Who, message: &Value, now: u64) {
        if message["refresh"] == true {
            self.engine.refresh();
        } else if let Some(source) = message["seen"].as_str() {
            if self.consent.sees(who, source) {
                self.engine.seen(source);
            }
        } else if let Some(id) = message["snooze"]["id"].as_str() {
            let source = id.split('/').next().unwrap_or_default();
            if self.consent.sees(who, source) {
                let hours = message["snooze"]["hours"].as_f64();
                self.engine.snooze(id, hours, now);
            }
        }
    }

    /// What only the page where the user connects services may say. False for
    /// what any mod may.
    fn managed(&mut self, from: &str, origin: Origin, message: &Value, now: u64) -> bool {
        let at = (self.pages.iter()).position(|page| page.from == from && page.origin == origin);
        if let Some(watch) = message["watch"].as_bool() {
            self.pages
                .retain(|page| page.from != from || page.origin != origin);
            if watch {
                self.pages.push(Page {
                    from: from.to_owned(),
                    origin,
                    setup: None,
                    last: None,
                });
                self.show_pages();
            }
            return true;
        }
        let done = if let Some(wanted) = message.get("add") {
            let others: Vec<String> = (self.engine.sources.iter())
                .map(|live| live.source.id.clone())
                .collect();
            self.engine.add(wanted, now).and_then(|id| {
                let kept = self.consent.added(&id, &others);
                if let Some(page) = at.and_then(|at| self.pages.get_mut(at)) {
                    page.setup = Some(id);
                }
                kept
            })
        } else if let Some(wanted) = message.get("token") {
            let (id, value) = (&wanted["id"], &wanted["value"]);
            self.engine.token(
                id.as_str().unwrap_or_default(),
                value.as_str().unwrap_or_default(),
            )
        } else if let Some(id) = message["remove"].as_str() {
            self.remove(id)
        } else if let Some(setup) = message.get("setup") {
            if let Some(page) = at.and_then(|at| self.pages.get_mut(at)) {
                page.setup = setup.as_str().map(str::to_owned);
            }
            Ok(())
        } else {
            return false;
        };
        let answer = match &done {
            Ok(()) => json!({ "reply": "events", "ok": true }),
            Err(error) => json!({ "reply": "events", "ok": false, "error": error }),
        };
        self.send(from, origin, &answer);
        self.show_pages();
        true
    }

    fn show_pages(&mut self) {
        for at in 0..self.pages.len() {
            let page = &self.pages[at];
            let now = self.engine.managed(page.setup.as_deref());
            if page.last.as_ref() == Some(&now) {
                continue;
            }
            self.send(&page.from, page.origin, &json!({ "connect": now }));
            self.pages[at].last = Some(now);
        }
    }

    fn send(&self, to: &str, origin: Origin, message: &Value) {
        match from_json(message) {
            Ok(message) => self.host.send_to_origin(origin, to, message),
            Err(error) => tracing::warn!("events: {to} is not told: {error}"),
        }
    }

    /// Tells the reader `at` how the log is now, if that changed.
    fn tell(&mut self, at: usize, now: u64) {
        let reader = &self.readers[at];
        let who = sender(&reader.from);
        let view = self.view(&who, &reader.words, now);
        if reader.last.as_ref() == Some(&view) {
            return;
        }
        let mut told = view.clone();
        told["now"] = json!(now);
        self.send(&reader.from, reader.origin, &json!({ "events": told }));
        self.readers[at].last = Some(view);
    }

    fn view(&self, who: &Who, words: &str, now: u64) -> Value {
        if self.engine.is_empty() {
            return json!({ "state": "empty" });
        }
        if !self.consent.allows(who) {
            let asking = self.asking.iter().any(|asked| asked.open(who));
            return json!({ "state": if asking { "asking" } else { "refused" } });
        }
        if self.is_off(who) {
            return json!({ "state": "off" });
        }
        let sees = |source: &str| source == LOCAL || self.consent.sees(who, source);
        let mut view = self.engine.view(&Look { words, sees: &sees }, now);
        view["state"] = json!("ready");
        if !words.is_empty() {
            view["words"] = json!(words);
        }
        view
    }

    /// Whether the user turned every source off for `who`.
    fn is_off(&self, who: &Who) -> bool {
        let mut sources = self.engine.sources.iter().peekable();
        sources.peek().is_some() && sources.all(|live| !self.consent.sees(who, &live.source.id))
    }

    fn tool(&mut self, search: Search, reply: mpsc::Sender<Told>) {
        let who = Who::Agents;
        if self.consent.allows(&who) || self.engine.is_empty() {
            let _ = reply.send(self.find(&search));
        } else if self.consent.may_ask(&who) {
            self.waiting.push((search, reply));
            self.ask_about(who);
        } else {
            let _ = reply.send(Err("the user said no: talk with them first".to_owned()));
        }
    }

    fn find(&self, search: &Search) -> Told {
        let now = time::now();
        let view = self.view(
            &Who::Agents,
            search.words.as_deref().unwrap_or_default(),
            now,
        );
        match view["state"].as_str() {
            Some("ready") => Ok(told::agent(&view, search, now)),
            Some("empty") => Err(
                "nothing is connected: the user adds GitHub Actions, Grafana, Cloudflare, ntfy or a webhook in Settings, Connections, Add".to_owned(),
            ),
            _ => Err(
                "the user turned this off; they can turn it on in Settings, Connections".to_owned(),
            ),
        }
    }

    /// The user or a reader decided about `who`, or about all, so what the
    /// user was still asked no longer counts: a late yes must not undo it.
    fn settle(&mut self, who: Option<&Who>) {
        let about = |asked: &Who| who.is_none_or(|who| who == asked);
        // The first is being asked; the others are not yet.
        let mut first = true;
        self.asking.retain(|asked| {
            let keep = std::mem::take(&mut first) || !about(&asked.who);
            if about(&asked.who) {
                asked.settled.store(true, Ordering::SeqCst);
            }
            keep
        });
        (self.withdraw)();
        if about(&Who::Agents) {
            for (_, reply) in std::mem::take(&mut self.waiting) {
                let _ = reply.send(Err(
                    "the user's events were just turned off: talk with them first".to_owned(),
                ));
            }
        }
    }

    /// Asks the user about `who`, after those already being asked about.
    fn ask_about(&mut self, who: Who) {
        if self.asking.iter().any(|asked| asked.open(&who)) {
            return;
        }
        self.asked += 1;
        let which = self.consent.identity(&who);
        self.asking.push_back(Asked {
            number: self.asked,
            who,
            which,
            settled: Arc::default(),
        });
        if self.asking.len() == 1 {
            self.ask_next();
        }
    }

    fn ask_next(&mut self) {
        // One told no since it was queued waits like any other.
        while let Some(next) = self.asking.front()
            && !self.consent.may_ask(&next.who)
        {
            if let Some(Asked { who, .. }) = self.asking.pop_front() {
                self.hear(&who, &Ok(false));
            }
        }
        let Some(next) = self.asking.front() else {
            return;
        };
        let (number, who, settled) = (next.number, next.who.clone(), Arc::clone(&next.settled));
        let (jobs, ask, wake) = (
            self.jobs.clone(),
            Arc::clone(&self.ask_user),
            self.host.clone(),
        );
        let spawned = thread::Builder::new()
            .name("events-ask".to_owned())
            .spawn(move || {
                let answer = ask(&who, &settled);
                let _ = jobs.send(Job::Answered(number, answer));
                wake.wake();
            });
        if let Err(error) = spawned {
            let _ = (self.jobs).send(Job::Answered(number, Err(error.to_string())));
            self.host.wake();
        }
    }

    fn answered(&mut self, number: u64, answer: Result<bool, String>) {
        let Some(at) = self.asking.iter().position(|asked| asked.number == number) else {
            return;
        };
        let Some(asked) = self.asking.remove(at) else {
            return;
        };
        let who = &asked.who;
        if asked.settled.load(Ordering::SeqCst) {
            // Too late to allow anything, but a no still counts as one.
            if answer == Ok(false) && !self.consent.allows(who) {
                let _ = self.consent.answered(who, false);
            }
            self.ask_next();
            return;
        }
        // The yes was for the window the user saw, not for one that took its
        // name since.
        let same = asked.which.is_some() && asked.which == self.consent.identity(who);
        let kept = match answer {
            Ok(true) if !same => Err("this window changed while you were asked".to_owned()),
            Ok(yes) => self.consent.answered(who, yes).map(|()| yes),
            Err(error) => Err(error),
        };
        if let Err(error) = &kept {
            tracing::warn!("asking about the events: {error}");
        }
        self.hear(who, &kept);
        self.shared();
        self.ask_next();
    }

    /// Tells `who` what became of its question.
    fn hear(&mut self, who: &Who, kept: &Result<bool, String>) {
        if *who == Who::Agents {
            for (search, reply) in std::mem::take(&mut self.waiting) {
                let _ = reply.send(match kept {
                    Ok(true) => self.find(&search),
                    Ok(false) => Err("the user said no: ask them what you need to know".to_owned()),
                    Err(error) => Err(error.clone()),
                });
            }
            return;
        }
        let Err(error) = kept else {
            // Those that read are told with everyone else.
            self.shared();
            return;
        };
        let told = json!({ "events": { "state": "unavailable", "error": error } });
        for reader in &self.readers {
            if sender(&reader.from) == *who {
                self.send(&reader.from, reader.origin, &told);
            }
        }
    }

    /// Whether the clock brings it anything to do.
    pub fn needs_tick(&self) -> bool {
        !self.engine.sources.is_empty() || self.engine.changed
    }
}

/// Says to a mod that the log can't be had.
pub(crate) fn unavailable(error: &str) -> Data {
    let told = json!({ "events": { "state": "unavailable", "error": error } });
    from_json(&told).unwrap_or(Data::Nil)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "desk_tests.rs"]
mod tests;
