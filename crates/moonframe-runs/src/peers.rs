//! The sessions on the user's other computers, as Sheprd tells them: it
//! exchanges its traces with those it is connected to. Without Sheprd, or
//! with one that cannot tell yet, there are none.

use {
    crate::{Heard, board::HERE, turns::OPEN},
    moonframe_providers::sheprd,
    serde::Deserialize,
    std::{
        collections::{BTreeMap, HashMap, HashSet},
        sync::{Arc, Mutex, PoisonError, mpsc::Sender},
        thread,
        time::{Duration, Instant},
    },
};

const WAIT: Duration = Duration::from_secs(20);
const MOST: u64 = 16 << 20;
/// How often to ask. Sheprd hears from the others about twice as often: asking
/// sooner than that tells nothing.
const EVERY: Duration = Duration::from_secs(120);
/// Word this old no longer says that a session goes on.
const OLD: i64 = 10 * 60_000;
/// How many computers are known by name before those away are forgotten: what
/// others tell must not grow without end.
const KNOWN: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Peer {
    /// Its own on the map: no session here can have it.
    pub(crate) id: String,
    pub(crate) app: String,
    pub(crate) host: String,
    pub(crate) title: Option<String>,
    pub(crate) cwd: String,
    /// As `Turns::runs` gives them.
    runs: Vec<(i64, i64)>,
}

#[derive(Deserialize)]
struct Told {
    sessions: Vec<Session>,
}

#[derive(Deserialize)]
struct Session {
    host_id: String,
    host: String,
    agent: String,
    native_id: String,
    title: Option<String>,
    cwd: Option<String>,
    local: bool,
    runs: Vec<Run>,
}

#[derive(Deserialize)]
struct Run {
    start: i64,
    end: Option<i64>,
}

/// The sessions of the last days, or `None` where Sheprd cannot tell.
type Ask = Arc<dyn Fn(i64) -> Option<Vec<Peer>> + Send + Sync>;

pub(crate) struct Peers {
    ask: Ask,
    every: Duration,
    asking: bool,
    asked: Option<Instant>,
    /// The most days asked for so far, which is what is asked again: a mod
    /// that shows fewer leaves the others out itself.
    days: i64,
    /// More were wanted while an answer was on its way.
    more: bool,
    found: Vec<Peer>,
    /// When `found` was told.
    told: i64,
}

impl Peers {
    pub(crate) fn sheprd() -> Self {
        let names = Mutex::new(Names::default());
        let ask: Ask = Arc::new(move |days| {
            // It may have been installed since.
            let program = sheprd::find()?;
            let days = days.to_string();
            let args = ["traces", "runs", "--remote", "--days", &days, "--json"];
            sheprd::run(&program, &args, WAIT, MOST)
                .and_then(|text| {
                    parse(
                        &text,
                        &mut names.lock().unwrap_or_else(PoisonError::into_inner),
                    )
                })
                .inspect_err(|error| tracing::debug!("runs: no other computers: {error}"))
                .ok()
        });
        Self::new(ask, EVERY)
    }

    pub(crate) fn new(ask: Ask, every: Duration) -> Self {
        Self {
            ask,
            every,
            asking: false,
            asked: None,
            days: 0,
            more: false,
            found: Vec::new(),
            told: 0,
        }
    }

    /// Asks on a thread of its own, unless it just did for as many days:
    /// `Heard::Peers` has the answer.
    pub(crate) fn look(&mut self, days: i64, inbox: &Sender<Heard>) {
        let wider = days > self.days;
        self.days = self.days.max(days);
        if self.asking {
            self.more |= wider;
            return;
        }
        let recent = |asked: Instant| asked.elapsed() < self.every / 2;
        if !wider && self.asked.is_some_and(recent) {
            return;
        }
        self.ask(inbox);
    }

    /// Asks for what an answer that just came left out, if anything.
    pub(crate) fn rest(&mut self, inbox: &Sender<Heard>) {
        if std::mem::take(&mut self.more) {
            self.ask(inbox);
        }
    }

    fn ask(&mut self, inbox: &Sender<Heard>) {
        let days = self.days;
        let (ask, inbox) = (Arc::clone(&self.ask), inbox.clone());
        let begun = thread::Builder::new()
            .name("runs-peers".to_owned())
            .spawn(move || {
                let _ = inbox.send(Heard::Peers(ask(days)));
            });
        self.asking = begun.is_ok();
        self.asked = Some(Instant::now());
    }

    /// Takes an answer, and says whether it is news. Without one, what was
    /// known stays.
    pub(crate) fn hear(&mut self, answer: Option<Vec<Peer>>, now: i64) -> bool {
        self.asking = false;
        let Some(found) = answer else {
            return false;
        };
        self.told = now;
        let news = self.found != found;
        self.found = found;
        news
    }

    pub(crate) fn every(&self) -> Duration {
        self.every
    }

    pub(crate) fn any(&self) -> bool {
        !self.found.is_empty()
    }

    /// Each with its runs as of `now`.
    pub(crate) fn iter(&self, now: i64) -> impl Iterator<Item = (&Peer, Vec<(i64, i64)>)> {
        let old = now - self.told > OLD;
        self.found.iter().map(move |peer| {
            let mut runs = peer.runs.clone();
            if old && let Some((start, end)) = runs.last_mut().filter(|(_, end)| *end == OPEN) {
                *end = self.told.max(*start + 1000);
            }
            (peer, runs)
        })
    }
}

fn parse(text: &str, names: &mut Names) -> Result<Vec<Peer>, String> {
    let told: Told = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut peers = told.sessions;
    peers.retain(|session| !session.local);
    names.learn(&peers);
    Ok(peers
        .into_iter()
        .map(|session| Peer {
            id: format!(
                "{}/{}:{}",
                session.host_id, session.agent, session.native_id
            ),
            app: name(session.agent),
            host: names.of(&session.host_id),
            title: session.title.filter(|title| !title.trim().is_empty()),
            cwd: session.cwd.unwrap_or_default(),
            runs: session
                .runs
                .iter()
                .map(|run| (run.start, run.end.unwrap_or(OPEN)))
                .collect(),
        })
        .collect())
}

/// An agent as the user calls it, the same as for the logs here.
fn name(agent: String) -> String {
    let known = crate::logs::App::ALL
        .iter()
        .find(|app| app.id() == agent.as_str());
    known.map_or(agent, |app| app.name().to_owned())
}

/// What each computer is called, by its id: its name without the network's
/// part, which comes and goes, and a number after the first of that name, as
/// the map gathers and picks sessions by it. One keeps what it was called
/// when others of its name turn up later, or it goes away for a while.
#[derive(Default)]
struct Names(HashMap<String, Named>);

struct Named {
    /// What it calls itself.
    label: String,
    name: String,
}

impl Names {
    fn learn(&mut self, sessions: &[Session]) {
        let found: BTreeMap<&str, &str> = sessions
            .iter()
            .map(|session| {
                let label = session.host.as_str();
                let label = label.strip_suffix(".local").unwrap_or(label);
                (session.host_id.as_str(), label)
            })
            .collect();
        // One its owner renamed gives its name back.
        self.0.retain(|id, named| {
            let label = found.get(id.as_str());
            label.is_none_or(|label| *label == named.label)
        });
        let new = found.keys().filter(|id| !self.0.contains_key(**id));
        if self.0.len() + new.count() > KNOWN {
            self.0.retain(|id, _| found.contains_key(id.as_str()));
        }
        let mut taken: HashSet<String> = self.0.values().map(|named| named.name.clone()).collect();
        taken.insert(HERE.to_owned());
        // How far each name was counted, so that many of one are not counted
        // from the first each time.
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for (id, label) in found {
            if self.0.contains_key(id) {
                continue;
            }
            let count = counts.entry(label).or_insert(1);
            let mut name = label.to_owned();
            while !taken.insert(name.clone()) {
                *count += 1;
                name = format!("{label} ({count})");
            }
            let label = label.to_owned();
            self.0.insert(id.to_owned(), Named { label, name });
        }
    }

    fn of(&self, id: &str) -> String {
        self.0
            .get(id)
            .map(|named| named.name.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;

    /// No other computers.
    pub(crate) fn none() -> Peers {
        Peers::new(Arc::new(|_| None), EVERY)
    }

    /// A session at work on `studio` since `start`.
    pub(crate) fn peer(start: i64) -> Peer {
        let text = format!(
            r#"{{"since":0,"at":1,"sessions":[
              {{"id":"x","host_id":"h1","host":"studio.local","agent":"claude","native_id":"n1",
                "title":"Tidy","cwd":"/home/me/.herdr/worktrees/moon/fix","local":false,
                "tokens_in":3,"runs":[{{"start":{start},"end":null}}]}},
              {{"id":"y","host_id":"h2","host":"here","agent":"omp","native_id":"n2",
                "title":null,"cwd":null,"local":true,"runs":[]}}]}}"#
        );
        let mut peers = parse(&text, &mut Names::default()).unwrap();
        assert_eq!(peers.len(), 1, "those here are read from their logs");
        peers.remove(0)
    }

    #[test]
    fn what_sheprd_tells_is_named_as_the_logs_here_are() {
        let peer = peer(5);
        assert_eq!(peer.id, "h1/claude:n1");
        assert_eq!(
            (peer.app.as_str(), peer.host.as_str()),
            ("Claude Code", "studio")
        );
        assert_eq!(peer.runs, [(5, OPEN)]);
        // An older Sheprd takes `runs` for a path.
        assert!(parse(r#"{"root":"/x"}"#, &mut Names::default()).is_err());
    }

    #[test]
    fn computers_of_one_name_stay_apart() {
        let mut names = Names::default();
        let mut hosts = |told: &[(&str, &str)]| -> Vec<String> {
            let sessions: Vec<String> = told
                .iter()
                .map(|(id, label)| {
                    format!(
                        r#"{{"host_id":"{id}","host":"{label}","agent":"pi","native_id":"n","local":false,"runs":[]}}"#
                    )
                })
                .collect();
            let text = format!(r#"{{"sessions":[{}]}}"#, sessions.join(","));
            let peers = parse(&text, &mut names).unwrap();
            peers.into_iter().map(|peer| peer.host).collect()
        };
        assert_eq!(hosts(&[("h2", "studio"), ("h3", "attic")]), [
            "studio", "attic"
        ]);
        // One before it by id leaves it its name, also while it is away.
        let both = [("h1", "studio.local"), ("h2", "studio.local")];
        assert_eq!(hosts(&both), ["studio (2)", "studio"]);
        assert_eq!(hosts(&both[..1]), ["studio (2)"]);
        assert_eq!(hosts(&both), ["studio (2)", "studio"]);
        // It was given another by its owner.
        assert_eq!(hosts(&[("h2", "den"), ("h4", "studio")]), ["den", "studio"]);
    }

    #[test]
    fn computers_that_come_and_go_are_forgotten_in_the_end() {
        let session = |id: String| Session {
            host_id: id,
            host: "studio".to_owned(),
            agent: "pi".to_owned(),
            native_id: "n".to_owned(),
            title: None,
            cwd: None,
            local: false,
            runs: Vec::new(),
        };
        let mut names = Names::default();
        for turn in 0..3 * KNOWN {
            names.learn(&[session("mine".to_owned()), session(format!("new{turn}"))]);
            assert!(names.0.len() <= KNOWN);
            assert_eq!(names.of("mine"), "studio");
        }
        // Many at once are all told apart, and none stays.
        let many: Vec<Session> = (0..20_000).map(|n| session(format!("many{n}"))).collect();
        names.learn(&many);
        let apart: HashSet<String> = many.iter().map(|one| names.of(&one.host_id)).collect();
        assert_eq!(apart.len(), many.len());
        names.learn(&[session("mine".to_owned())]);
        assert_eq!(names.0.len(), 1);
    }

    #[test]
    fn more_days_are_asked_for_at_once_and_fewer_are_not() {
        let (inbox, heard) = std::sync::mpsc::channel();
        let (tell, asked) = std::sync::mpsc::channel();
        let ask = move |days| {
            tell.send(days).unwrap();
            None
        };
        let mut peers = Peers::new(Arc::new(ask), EVERY);
        let answer = |peers: &mut Peers| {
            let Ok(Heard::Peers(answer)) = heard.recv() else {
                panic!("no answer");
            };
            peers.hear(answer, 0);
            peers.rest(&inbox);
        };
        peers.look(1, &inbox);
        // While it is asked for one.
        peers.look(7, &inbox);
        answer(&mut peers);
        answer(&mut peers);
        // It just heard of these.
        peers.look(1, &inbox);
        peers.look(7, &inbox);
        peers.look(30, &inbox);
        answer(&mut peers);
        drop(peers);
        assert_eq!(asked.iter().collect::<Vec<i64>>(), [1, 7, 30]);
    }

    #[test]
    fn old_word_no_longer_says_that_a_session_goes_on() {
        let mut peers = none();
        assert!(peers.hear(Some(vec![peer(5000)]), 60_000));
        assert!(!peers.hear(Some(vec![peer(5000)]), 60_000));
        assert!(!peers.hear(None, 90_000) && peers.any());
        let runs = |now| peers.iter(now).next().unwrap().1;
        assert_eq!(runs(120_000), [(5000, OPEN)]);
        assert_eq!(runs(60_000 + OLD + 1), [(5000, 60_000)]);
    }
}
