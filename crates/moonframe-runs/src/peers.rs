//! The sessions on the user's other computers, as Sheprd tells them: it
//! exchanges its traces with those it is connected to. Without Sheprd, or
//! with one that cannot tell yet, there are none.

use {
    crate::{Heard, turns::OPEN},
    moonframe_providers::sheprd,
    serde::Deserialize,
    std::{
        sync::{Arc, mpsc::Sender},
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
    found: Vec<Peer>,
    /// When `found` was told.
    told: i64,
}

impl Peers {
    pub(crate) fn sheprd() -> Self {
        let ask: Ask = Arc::new(|days| {
            // It may have been installed since.
            let program = sheprd::find()?;
            let days = days.to_string();
            let args = ["traces", "runs", "--remote", "--days", &days, "--json"];
            sheprd::run(&program, &args, WAIT, MOST)
                .and_then(|text| parse(&text))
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
            found: Vec::new(),
            told: 0,
        }
    }

    /// Asks on a thread of its own, unless it just did: `Heard::Peers` has
    /// the answer.
    pub(crate) fn look(&mut self, days: i64, inbox: &Sender<Heard>) {
        if self.asking
            || self
                .asked
                .is_some_and(|asked| asked.elapsed() < self.every / 2)
        {
            return;
        }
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

fn parse(text: &str) -> Result<Vec<Peer>, String> {
    let told: Told = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let peers = told.sessions.into_iter().filter(|session| !session.local);
    Ok(peers
        .map(|session| Peer {
            id: format!(
                "{}/{}:{}",
                session.host_id, session.agent, session.native_id
            ),
            app: name(session.agent),
            host: computer(&session.host),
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

/// Its name without the network's part, which comes and goes.
fn computer(label: &str) -> String {
    label.strip_suffix(".local").unwrap_or(label).to_owned()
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
        let mut peers = parse(&text).unwrap();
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
        assert!(parse(r#"{"root":"/x"}"#).is_err());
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
