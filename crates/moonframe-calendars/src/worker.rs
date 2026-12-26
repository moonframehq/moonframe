//! The thread that reads the calendars. It alone holds the source, which
//! may wait on the disk or on the user, and sleeps until it is asked
//! something, a calendar changes, or the day does.

use {
    crate::{
        answer,
        consent::{Consent, Who},
        events::{Ask, Search, Source, today},
    },
    chrono::{Local, NaiveDate, NaiveTime},
    moonframe_connections::{Act, Connection, Fact, State},
    moonframe_core::Data,
    moonframe_providers::{Handle, Origin},
    serde::Deserialize,
    std::{
        collections::VecDeque,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::Duration,
    },
};

/// Most mods that hear of changes at once; the one that asked longest ago
/// gives way.
const MOST_READERS: usize = 32;
/// Longest sleep while a view shows today: the clock may be set, or the
/// Mac may have slept past midnight.
const NAP: Duration = Duration::from_secs(10 * 60);

/// How Settings and the question show the calendars.
pub(crate) const ID: &str = "mac";
pub(crate) const KIND: &str = "calendar";
pub(crate) const TITLE: &str = "This Mac's calendars";
pub(crate) const ICON: &str = "calendar-days";
pub(crate) const COLOR: &str = "#ef4444";

type Told = Result<String, String>;
/// Asks about a reader, unless that was settled before the user sees it.
pub(crate) type AskUser = Arc<dyn Fn(&Who, &Arc<AtomicBool>) -> Result<bool, String> + Send + Sync>;
/// Takes back the questions that are settled.
pub(crate) type Withdraw = Box<dyn Fn() + Send>;
/// Wakes what shows who may read.
pub(crate) type Tell = Box<dyn Fn() + Send>;

pub(crate) enum Job {
    // keep-sorted start
    /// What the user does in Settings.
    Act(Act, mpsc::Sender<Result<(), String>>),
    /// The user's answer to a question by its number, or why there is none.
    Answered(u64, Result<bool, String>),
    /// Something in a calendar changed, which only macOS tells.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Changed,
    /// A mod's message.
    Heard {
        from: String,
        origin: Origin,
        msg: Message,
    },
    /// Settings wants to show the calendars.
    List(mpsc::Sender<Connection>),
    Quit,
    /// An agent's question, and where its answer goes.
    Tool(Tool, mpsc::Sender<Told>),
    // keep-sorted end
}

/// `{ show = { view, at, day } }`, `{ again = true }` or `{ stop = true }`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Message {
    #[serde(default)]
    pub show: Option<Ask>,
    /// The user asked to be asked once more.
    #[serde(default)]
    pub again: bool,
    #[serde(default)]
    pub stop: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "tool", content = "args", rename_all = "snake_case")]
pub(crate) enum Tool {
    // keep-sorted start
    CalendarEvents(Search),
    CalendarStopSharing {},
    // keep-sorted end
}

/// A mod that shows some days, and what it last heard of them.
struct Reader {
    from: String,
    origin: Origin,
    ask: Ask,
    last: Option<Data>,
}

/// A question to the user about a reader.
struct Asked {
    number: u64,
    who: Who,
    /// Which reader it was as the user was asked.
    which: Option<String>,
    /// A yes no longer counts. The question may still be on the screen, and
    /// keeps its place in the queue until it is not: else a window that asks
    /// and stops in turn would stack dialogs.
    settled: Arc<AtomicBool>,
}

impl Asked {
    fn open(&self, who: &Who) -> bool {
        self.who == *who && !self.settled.load(Ordering::SeqCst)
    }
}

pub(crate) struct Worker {
    pub host: Handle,
    pub jobs: mpsc::Sender<Job>,
    pub source: Box<dyn Source>,
    pub consent: Consent,
    pub ask_user: AskUser,
    pub withdraw: Withdraw,
    /// Who may read changed.
    pub tell: Tell,
    readers: Vec<Reader>,
    /// Agents' questions that wait for the user's answer.
    waiting: Vec<(Search, mpsc::Sender<Told>)>,
    /// Who the user is being asked about, then who is next.
    asking: VecDeque<Asked>,
    /// The last question's number.
    asked: u64,
    day: NaiveDate,
}

fn state(state: &str, error: Option<&str>) -> Data {
    let mut fields = vec![("state", Data::from(state))];
    if let Some(error) = error {
        fields.push(("error", error.into()));
    }
    Data::map(fields)
}

impl Worker {
    pub fn new(
        host: Handle,
        jobs: mpsc::Sender<Job>,
        source: Box<dyn Source>,
        consent: Consent,
        ask_user: AskUser,
        withdraw: Withdraw,
        tell: Tell,
    ) -> Self {
        Self {
            host,
            jobs,
            source,
            consent,
            ask_user,
            withdraw,
            tell,
            readers: Vec::new(),
            waiting: Vec::new(),
            asking: VecDeque::new(),
            asked: 0,
            day: today(),
        }
    }

    pub fn run(mut self, inbox: &mpsc::Receiver<Job>) {
        loop {
            let next = if self.readers.is_empty() {
                inbox
                    .recv()
                    .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
            } else {
                inbox.recv_timeout(until_tomorrow().min(NAP))
            };
            match next {
                Ok(Job::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    self.stop();
                    return;
                },
                Ok(job) => self.take(job),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.day != today() {
                        self.refresh();
                    }
                },
            }
        }
    }

    pub fn take(&mut self, job: Job) {
        match job {
            Job::Act(act, reply) => {
                let _ = reply.send(self.act(act));
            },
            Job::List(reply) => {
                let _ = reply.send(self.connection());
            },
            Job::Answered(number, answer) => self.answered(number, answer),
            Job::Changed => self.refresh(),
            Job::Heard { from, origin, msg } => self.heard(from, origin, msg),
            Job::Quit => self.stop(),
            Job::Tool(Tool::CalendarEvents(search), reply) => self.tool(search, reply),
            Job::Tool(Tool::CalendarStopSharing {}, reply) => {
                let told = self.consent.revoke(None);
                self.readers
                    .iter_mut()
                    .for_each(|reader| reader.last = None);
                self.settle(None);
                self.shared();
                let _ = reply.send(told.map(|()| {
                    "No window or agent of this app can read the user's calendars now.".to_owned()
                }));
            },
        }
    }

    /// The provider is gone, so nobody hears an answer: what the user is
    /// asked goes too, and the agents that wait are told.
    fn stop(&mut self) {
        for asked in self.asking.drain(..) {
            asked.settled.store(true, Ordering::SeqCst);
        }
        (self.withdraw)();
        for (_, reply) in self.waiting.drain(..) {
            let _ = reply.send(Err("the calendars were just stopped: try again".to_owned()));
        }
    }

    /// Who may read changed: those that show days hear, and so does Settings.
    fn shared(&mut self) {
        self.refresh();
        (self.tell)();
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
            let allowed = self.consent.allows(&Who::Agents);
            for (search, reply) in std::mem::take(&mut self.waiting) {
                let _ = reply.send(if allowed {
                    self.find(&search)
                } else {
                    Err(
                        "the user's calendars were just turned off: talk with them first"
                            .to_owned(),
                    )
                });
            }
        }
    }

    fn act(&mut self, act: Act) -> Result<(), String> {
        let who = match &act {
            Act::Allow { who, .. } => Some(who.clone().into()),
            Act::Connect | Act::SignIn => Some(Who::Agents),
            Act::Disconnect | Act::Turn(_) => None,
        };
        let done = match act {
            Act::Allow { who, allowed } => self.consent.turn(&who.into(), allowed),
            // Settings asks for the user, so nothing else needs to; macOS
            // may still.
            Act::Connect | Act::SignIn => {
                (self.source.access()).and_then(|()| self.consent.turn(&Who::Agents, true))
            },
            Act::Disconnect => self.consent.forget(),
            Act::Turn(_) => Err("the calendars have no switch".to_owned()),
        };
        self.settle(who.as_ref());
        self.shared();
        done
    }

    fn connection(&self) -> Connection {
        let readers = self.consent.readers();
        Connection {
            icon: ICON.to_owned(),
            color: Some(COLOR.to_owned()),
            state: match self.source.denied() {
                Some(why) => State::Failed(why),
                None if readers.is_empty() => State::Available,
                None => State::Connected,
            },
            read_only: true,
            readers,
            facts: vec![
                Fact::new("From", "The Calendar app on this Mac"),
                Fact::new("Kept here", "Nothing; read when needed"),
            ],
            ..Connection::new(ID, KIND, TITLE)
        }
    }

    fn heard(&mut self, from: String, origin: Origin, msg: Message) {
        let who = Who::sender(&from);
        let known = self
            .readers
            .iter()
            .position(|reader| reader.from == from && reader.origin == origin)
            .map(|at| self.readers.remove(at));
        if msg.stop {
            self.readers
                .retain(|reader| Who::sender(&reader.from) != who);
            if let Err(error) = self.consent.revoke(Some(&who)) {
                tracing::warn!("calendars: {error}");
            }
            self.settle(Some(&who));
            (self.tell)();
            return;
        }
        let Some(ask) = msg.show.or_else(|| known.map(|reader| reader.ask)) else {
            return;
        };
        if self.readers.len() >= MOST_READERS {
            self.readers.remove(0);
        }
        self.readers.push(Reader {
            from,
            origin,
            ask,
            last: None,
        });
        let allowed = self.consent.allows(&who);
        // A no stands until the user asks for the question again, and one in
        // Settings until it is changed there: `again` is only the mod's word.
        let ask = (msg.again || !self.consent.refused(&who))
            && !self.consent.is_off(&who)
            && self.consent.may_ask(&who);
        if !allowed && ask {
            self.ask_about(who);
        }
        let at = self.readers.len() - 1;
        self.tell(at);
    }

    fn tool(&mut self, search: Search, reply: mpsc::Sender<Told>) {
        if self.consent.allows(&Who::Agents) {
            let _ = reply.send(self.find(&search));
        } else if self.consent.is_off(&Who::Agents) {
            let _ = reply.send(Err(
                "the user turned this off; they can turn it on in Settings, Connections".to_owned(),
            ));
        } else if self.consent.may_ask(&Who::Agents) {
            self.waiting.push((search, reply));
            self.ask_about(Who::Agents);
        } else {
            let _ = reply.send(Err("the user said no: talk with them first".to_owned()));
        }
    }

    fn find(&self, search: &Search) -> Told {
        let span = search.span(today())?;
        self.source.access()?;
        let mut events = self.source.events(span.from, span.to)?;
        if let Some(words) = &search.words {
            let words = words.to_lowercase();
            events.retain(|event| event.says(&words));
        }
        events.sort_by_key(|event| (event.start, event.end));
        Ok(answer::told(&events, Local::now().naive_local()))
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
        let (jobs, ask) = (self.jobs.clone(), Arc::clone(&self.ask_user));
        let spawned = thread::Builder::new()
            .name("calendars-ask".to_owned())
            .spawn(move || {
                let answer = ask(&who, &settled);
                let _ = jobs.send(Job::Answered(number, answer));
            });
        if let Err(error) = spawned {
            let _ = self
                .jobs
                .send(Job::Answered(number, Err(error.to_string())));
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
            tracing::warn!("asking about the calendars: {error}");
        }
        self.hear(who, &kept);
        if kept == Ok(true) {
            (self.tell)();
        }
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
        for at in 0..self.readers.len() {
            if Who::sender(&self.readers[at].from) == *who {
                match kept {
                    Err(error) => self.say(at, state("unavailable", Some(error))),
                    Ok(_) => self.tell(at),
                }
            }
        }
    }

    fn refresh(&mut self) {
        self.day = today();
        for at in 0..self.readers.len() {
            self.tell(at);
        }
    }

    /// Tells the reader `at` how its days are now, if that changed.
    fn tell(&mut self, at: usize) {
        let reader = &self.readers[at];
        let who = Who::sender(&reader.from);
        let now = if self.consent.allows(&who) {
            self.look(&reader.ask)
                .unwrap_or_else(|error| state("unavailable", Some(&error)))
        } else if self.asking.iter().any(|asked| asked.open(&who)) {
            state("asking", None)
        } else if self.consent.is_off(&who) {
            state("off", None)
        } else {
            state("refused", None)
        };
        self.say(at, now);
    }

    fn look(&self, ask: &Ask) -> Result<Data, String> {
        let today = today();
        let span = ask.span(today, self.source.week_starts())?;
        self.source.access()?;
        let mut events = self.source.events(span.from, span.to)?;
        events.sort_by_key(|event| (event.start, event.end));
        Ok(answer::view(&span, &events, today))
    }

    fn say(&mut self, at: usize, now: Data) {
        let reader = &mut self.readers[at];
        if reader.last.as_ref() == Some(&now) {
            return;
        }
        let msg = Data::map([("calendar", now.clone())]);
        reader.last = Some(now);
        self.host.send_to_origin(reader.origin, &reader.from, msg);
    }
}

fn until_tomorrow() -> Duration {
    let now = Local::now().naive_local();
    now.date()
        .succ_opt()
        .map(|day| day.and_time(NaiveTime::MIN) - now)
        .and_then(|left| left.to_std().ok())
        .unwrap_or(NAP)
        + Duration::from_secs(1)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
