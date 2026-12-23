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
        sync::{Arc, mpsc},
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
pub(crate) type AskUser = Arc<dyn Fn(&Who) -> Result<bool, String> + Send + Sync>;
/// Wakes what shows who may read.
pub(crate) type Tell = Box<dyn Fn() + Send>;

pub(crate) enum Job {
    /// What the user does in Settings.
    Act(Act, mpsc::Sender<Result<(), String>>),
    /// The user's answer about a reader, or why there is none.
    Answered(Who, Result<bool, String>),
    /// Something in a calendar changed.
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
    CalendarEvents(Search),
    CalendarStopSharing {},
}

/// A mod that shows some days, and what it last heard of them.
struct Reader {
    from: String,
    origin: Origin,
    ask: Ask,
    last: Option<Data>,
}

pub(crate) struct Worker {
    pub host: Handle,
    pub jobs: mpsc::Sender<Job>,
    pub source: Box<dyn Source>,
    pub consent: Consent,
    pub ask_user: AskUser,
    /// Who may read changed.
    pub tell: Tell,
    readers: Vec<Reader>,
    /// Agents' questions that wait for the user's answer.
    waiting: Vec<(Search, mpsc::Sender<Told>)>,
    /// Who the user is being asked about, then who is next.
    asking: VecDeque<Who>,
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
        tell: Tell,
    ) -> Self {
        Self {
            host,
            jobs,
            source,
            consent,
            ask_user,
            tell,
            readers: Vec::new(),
            waiting: Vec::new(),
            asking: VecDeque::new(),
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
                Ok(Job::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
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
            Job::Answered(who, answer) => self.answered(&who, answer),
            Job::Changed => self.refresh(),
            Job::Heard { from, origin, msg } => self.heard(from, origin, msg),
            Job::Quit => {},
            Job::Tool(Tool::CalendarEvents(search), reply) => self.tool(search, reply),
            Job::Tool(Tool::CalendarStopSharing {}, reply) => {
                let told = self.consent.revoke(None);
                self.readers
                    .iter_mut()
                    .for_each(|reader| reader.last = None);
                self.shared();
                let _ = reply.send(told.map(|()| {
                    "No window or agent of this app can read the user's calendars now.".to_owned()
                }));
            },
        }
    }

    /// Who may read changed: those that show days hear, and so does Settings.
    fn shared(&mut self) {
        self.refresh();
        (self.tell)();
    }

    fn act(&mut self, act: Act) -> Result<(), String> {
        let done = match act {
            Act::Allow { who, allowed } => self.consent.turn(&who.into(), allowed),
            // Settings asks for the user, so nothing else needs to; macOS
            // may still.
            Act::Connect | Act::SignIn => {
                (self.source.access()).and_then(|()| self.consent.turn(&Who::Agents, true))
            },
            Act::Disconnect => self.consent.forget(),
        };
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
                self.host.fail(error);
            }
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
        if self.asking.contains(&who) {
            return;
        }
        self.asking.push_back(who);
        if self.asking.len() == 1 {
            self.ask_next();
        }
    }

    fn ask_next(&mut self) {
        let Some(who) = self.asking.front().cloned() else {
            return;
        };
        let (jobs, ask) = (self.jobs.clone(), Arc::clone(&self.ask_user));
        let asked = who.clone();
        let spawned = thread::Builder::new()
            .name("calendars-ask".to_owned())
            .spawn(move || {
                let answer = ask(&asked);
                let _ = jobs.send(Job::Answered(asked, answer));
            });
        if let Err(error) = spawned {
            let _ = self.jobs.send(Job::Answered(who, Err(error.to_string())));
        }
    }

    fn answered(&mut self, who: &Who, answer: Result<bool, String>) {
        self.asking.retain(|asked| asked != who);
        let kept = answer.and_then(|yes| self.consent.answered(who, yes).map(|()| yes));
        if let Err(error) = &kept {
            tracing::warn!("asking about the calendars: {error}");
        }
        if *who == Who::Agents {
            for (search, reply) in std::mem::take(&mut self.waiting) {
                let _ = reply.send(match &kept {
                    Ok(true) => self.find(&search),
                    Ok(false) => Err("the user said no: ask them what you need to know".to_owned()),
                    Err(error) => Err(error.clone()),
                });
            }
        } else {
            for at in 0..self.readers.len() {
                if Who::sender(&self.readers[at].from) == *who {
                    match &kept {
                        Err(error) => self.say(at, state("unavailable", Some(error))),
                        Ok(_) => self.tell(at),
                    }
                }
            }
        }
        if kept == Ok(true) {
            (self.tell)();
        }
        self.ask_next();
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
        } else if self.asking.contains(&who) {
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
