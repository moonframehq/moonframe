//! The thread that keeps the feeds: it alone writes them down, tells the app
//! and the mods, and sleeps until a feed is due or a mod asks. Feeds are
//! fetched on a few threads beside it, so a slow server holds nothing up.

use {
    crate::{
        fetch::{Answer, Fetcher, Validators},
        parse::Feed,
        store::{Due, Store},
    },
    moonframe_providers::{Handle, from_json, native::Origin},
    serde_json::{Value, json},
    std::{
        collections::{HashSet, VecDeque},
        sync::{Arc, Mutex, PoisonError, mpsc},
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
};

/// Feeds fetched at once.
const FETCHES: usize = 4;
/// The least between two publications while feeds come in: each has every
/// reader draw again, and a hundred feeds may all have news.
const PUBLISH: Duration = Duration::from_secs(1);
/// Seconds between two refreshes of all the feeds: they are others' servers.
const REFRESH: i64 = 30;
/// Addresses looked for at once, each on a thread, and those that wait.
const FINDS: usize = 6;
const WAITING: usize = 100;
/// The longest sleep with a feed to ask: this thread's sleep stands still
/// while the machine's does.
const NAP: Duration = Duration::from_secs(600);

pub(crate) enum Job {
    Heard(Asker, Value),
    Fetched(i64, Result<Answer, String>),
    Found(Asker, Value, String, Found),
    Quit,
}

/// A feed looked for: its own address, what it holds and its validators.
type Found = Result<(String, Feed, Validators), String>;

/// Who asked, to answer.
#[derive(Clone)]
pub(crate) struct Asker {
    pub(crate) from: String,
    pub(crate) origin: Origin,
}

pub(crate) struct Worker {
    pub(crate) host: Handle,
    pub(crate) store: Store,
    pub(crate) fetcher: Fetcher,
    /// Seconds between two asks of a feed.
    pub(crate) every: i64,
    pub(crate) jobs: mpsc::Sender<Job>,
    fetching: HashSet<i64>,
    finding: usize,
    /// When all were last asked for, in unix seconds.
    refreshed: i64,
    /// Addresses to look for, with who asked and what the answer holds.
    waiting: VecDeque<(Asker, Value, String)>,
    /// What the app was last told, and when.
    told: Value,
    told_at: Option<Instant>,
}

impl Worker {
    pub(crate) fn new(
        host: Handle,
        store: Store,
        fetcher: Fetcher,
        every: i64,
        jobs: mpsc::Sender<Job>,
    ) -> Self {
        Self {
            host,
            store,
            fetcher,
            every,
            jobs,
            fetching: HashSet::new(),
            finding: 0,
            refreshed: 0,
            waiting: VecDeque::new(),
            told: Value::Null,
            told_at: None,
        }
    }

    pub(crate) fn run(mut self, inbox: &mpsc::Receiver<Job>) {
        // One of several feeds being fetched came in: more follow, the last of
        // which is always told.
        let mut coming = false;
        loop {
            self.ask(false);
            let recent = self.told_at.is_some_and(|at| at.elapsed() < PUBLISH);
            if !(coming && recent && !self.fetching.is_empty()) {
                self.tell();
            }
            let job = match self.nap() {
                None => inbox.recv().ok(),
                Some(nap) => match inbox.recv_timeout(nap) {
                    Ok(job) => Some(job),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => None,
                },
            };
            coming = matches!(job, Some(Job::Fetched(..)));
            match job {
                None | Some(Job::Quit) => return,
                Some(Job::Heard(asker, message)) => self.heard(asker, &message),
                Some(Job::Fetched(id, answer)) => self.fetched(id, answer),
                Some(Job::Found(asker, reply, address, found)) => {
                    self.found(&asker, reply, &address, found);
                },
            }
        }
    }

    /// How long until a feed is due; none while nothing is to come by itself.
    fn nap(&self) -> Option<Duration> {
        // Those being fetched are still due, and end with a job.
        if !self.fetching.is_empty() {
            return None;
        }
        let next = logged(self.store.next())??;
        let wait = u64::try_from(next - now()).unwrap_or(0).max(1);
        Some(Duration::from_secs(wait).min(NAP))
    }

    /// Fetches the feeds that are due, or all of them.
    fn ask(&mut self, all: bool) {
        if !self.fetching.is_empty() {
            return;
        }
        let Some(due) = logged(self.store.due(now(), all)) else {
            return;
        };
        self.fetching = due.iter().map(|due| due.id).collect();
        let threads = due.len().min(FETCHES);
        let queue = Arc::new(Mutex::new(VecDeque::from(due)));
        for _ in 0..threads {
            let (queue, jobs) = (Arc::clone(&queue), self.jobs.clone());
            let fetcher = self.fetcher.clone();
            let next = move || -> Option<Due> {
                let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
                queue.pop_front()
            };
            let run = move || {
                while let Some(due) = next() {
                    let answer = fetcher.again(&due.url, &due.known);
                    if jobs.send(Job::Fetched(due.id, answer)).is_err() {
                        return;
                    }
                }
            };
            if let Err(error) = thread::Builder::new()
                .name("feeds-fetch".to_owned())
                .spawn(run)
            {
                tracing::warn!("cannot fetch feeds: {error}");
            }
        }
    }

    fn fetched(&mut self, id: i64, answer: Result<Answer, String>) {
        self.fetching.remove(&id);
        let (now, due) = (now(), now() + self.every);
        logged(match answer {
            Ok(Answer::Same) => self.store.same(id, due),
            Ok(Answer::New(feed, known)) => self.store.update(id, &feed, &known, now, due),
            Err(error) => self.store.failed(id, &error, now, self.every),
        });
    }

    fn heard(&mut self, asker: Asker, message: &Value) {
        let Some(action) = ACTIONS.iter().find(|action| !message[**action].is_null()) else {
            return;
        };
        let what = &message[*action];
        let id = message.get("id").filter(|id| !id.is_null());
        let reply = json!({ "reply": id.unwrap_or(&json!(action)), "action": action });
        if *action == "add" {
            return self.find(asker, reply, what.as_str().unwrap_or_default());
        }
        let done = match *action {
            "refresh" => {
                if now() - self.refreshed >= REFRESH {
                    self.refreshed = now();
                    self.ask(true);
                }
                Ok(json!({}))
            },
            "followed" => self.followed(what),
            "read_all" if what == true => kept(self.store.read_all(None)),
            "read_all" => self.on(what, |store, id| store.read_all(Some(id)).map(|()| true)),
            "remove" => self.on(what, Store::remove),
            "unread" => self.on(what, |store, id| store.set_read(id, false)),
            "star" => self.on(what, |store, id| store.star(id, message["on"] != false)),
            _ => self.open(what),
        };
        self.answer(&asker, reply, done);
    }

    /// Whether the feed at an address is followed. `app.feeds` tells no feed's
    /// address, and this only of one the asker knows.
    fn followed(&self, what: &Value) -> Result<Value, String> {
        let address = self.fetcher.address(what.as_str().unwrap_or_default())?;
        let id = self
            .store
            .followed(&address)
            .map_err(|error| error.to_string())?;
        Ok(json!({ "address": what, "feed": id.map(|id| id.to_string()) }))
    }

    fn open(&self, what: &Value) -> Result<Value, String> {
        let id = number(what)?;
        self.on(what, |store, id| store.set_read(id, true))?;
        let article = self.store.article(id).map_err(|error| error.to_string())?;
        Ok(json!({ "article": article }))
    }

    /// Does `act` to the feed or entry `what` names.
    fn on(
        &self,
        what: &Value,
        act: impl FnOnce(&Store, i64) -> rusqlite::Result<bool>,
    ) -> Result<Value, String> {
        match act(&self.store, number(what)?) {
            Ok(true) => Ok(json!({})),
            Ok(false) => Err("It is no longer there".to_owned()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Has the feed at `typed` looked for; [`Worker::found`] answers.
    fn find(&mut self, asker: Asker, reply: Value, typed: &str) {
        let address = self.fetcher.address(typed).and_then(|address| {
            if self.waiting.len() < WAITING {
                Ok(address)
            } else {
                Err("Other feeds are still being added".to_owned())
            }
        });
        match address {
            Ok(address) => {
                self.waiting.push_back((asker, reply, address));
                self.look();
            },
            Err(error) => self.answer(&asker, reply, Err(error)),
        }
    }

    /// Looks for the addresses that wait, as many at once as may be.
    fn look(&mut self) {
        while self.finding < FINDS
            && let Some((asker, reply, address)) = self.waiting.pop_front()
        {
            let (fetcher, jobs) = (self.fetcher.clone(), self.jobs.clone());
            let (to, back) = (asker.clone(), reply.clone());
            let run = move || {
                let found = fetcher.find(&address);
                let _ = jobs.send(Job::Found(to, back, address, found));
            };
            match thread::Builder::new()
                .name("feeds-find".to_owned())
                .spawn(run)
            {
                Ok(_) => self.finding += 1,
                Err(error) => self.answer(&asker, reply, Err(error.to_string())),
            }
        }
    }

    fn found(&mut self, asker: &Asker, reply: Value, address: &str, found: Found) {
        self.finding = self.finding.saturating_sub(1);
        self.look();
        let now = now();
        let done = found.and_then(|(url, feed, known)| {
            let id = self.store.add(&url, &feed, &known, now, now + self.every)?;
            logged(self.store.given(id, address));
            Ok(json!({ "feed": id.to_string() }))
        });
        // The feed is in `app.feeds` by the time the mod hears of it.
        self.tell();
        self.answer(asker, reply, done);
    }

    fn answer(&self, asker: &Asker, reply: Value, done: Result<Value, String>) {
        answer(&self.host, asker, reply, done);
    }

    /// Shares the feeds, when anything changed.
    fn tell(&mut self) {
        let Some(mut shared) = logged(self.store.shared()) else {
            return;
        };
        shared["available"] = true.into();
        shared["refreshing"] = (!self.fetching.is_empty()).into();
        if shared != self.told {
            self.host.publish_json(&shared);
            self.told = shared;
            self.told_at = Some(Instant::now());
        }
    }
}

/// What a mod may ask.
const ACTIONS: &[&str] = &[
    "add", "followed", "open", "read_all", "refresh", "remove", "star", "unread",
];

/// Answers a mod: `reply` with how it went.
pub(crate) fn answer(host: &Handle, asker: &Asker, mut reply: Value, done: Result<Value, String>) {
    reply["ok"] = done.is_ok().into();
    match done {
        Ok(Value::Object(fields)) => {
            for (key, value) in fields {
                reply[key] = value;
            }
        },
        Ok(_) => {},
        Err(error) => reply["error"] = error.into(),
    }
    match from_json(&reply) {
        Ok(reply) => host.send_to_origin(asker.origin, &asker.from, reply),
        Err(error) => tracing::warn!("cannot answer {}: {error}", asker.from),
    }
}

/// An id as it was shared.
fn number(id: &Value) -> Result<i64, String> {
    id.as_str()
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| "not a feed's or an entry's id".to_owned())
}

fn kept(done: rusqlite::Result<()>) -> Result<Value, String> {
    done.map(|()| json!({})).map_err(|error| error.to_string())
}

fn logged<T>(done: rusqlite::Result<T>) -> Option<T> {
    done.inspect_err(|error| tracing::warn!("feeds: {error}"))
        .ok()
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok())
        .unwrap_or_default()
}
