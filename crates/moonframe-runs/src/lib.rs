//! The `runs` native provider: when each agent session on this computer
//! worked, and which one started it, out of the logs Claude Code, Codex and Pi
//! keep. It is what `ui.agent_map` draws.
//!
//! `{ look = true, days? }` answers `{ runs = { board, sessions, hosts } }`:
//! `board` is JSON text in parts, as the map's `data` takes it, and `hosts`
//! how many computers the sessions ran on. From then on, once a log changed,
//! the mod hears `{ runs_stale = n }`, one time, until it looks again: a map
//! no one sees asks nothing, and so costs nothing. `{ look = false }` ends
//! that.
//!
//! `{ look = true, talk = true, days? }` answers what the agents said to each
//! other instead, a day of it unless asked for more: `{ runs = { talk,
//! messages } }`, `talk` being the parts `ui.agent_map` takes to show a list.
//! Without it no words are kept.
//!
//! Titles, projects and words say much about a user, so only the mods in `[settings]
//! readers` are answered and nothing is published but `{ available }`. Nothing
//! read is written anywhere, and the logs are never changed.
//!
//! Sessions on the user's other computers come from Sheprd (`peers`), which
//! keeps their traces: they are told once it answers, as a change is.
//!
//! Logs are read on threads of their own, whole the first time and after that
//! only what was added.

// keep-sorted start
mod board;
mod logs;
mod peers;
mod project;
mod said;
mod turns;
mod watch;
// keep-sorted end

use {
    logs::Logs,
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, Origin, from_json, to_json},
    peers::{Peer, Peers},
    said::Said,
    serde_json::{Value, json},
    std::{
        sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
    watch::Watch,
};

/// The days read unless asked otherwise, and the most.
const DAYS: i64 = 7;
/// The days of messages.
const TALK_DAYS: i64 = 1;
const MOST_DAYS: i64 = 30;
/// The least time between two notes that something changed: an agent at work
/// writes many lines a second.
const REST: Duration = Duration::from_secs(3);
/// With a session at work, or others on other computers, the map is told it
/// is stale this often even when nothing is written here: one that was cut off
/// shows as ended, and Sheprd is asked again.
const WORKING: Duration = Duration::from_secs(120);
/// The least time before what was said is told stale for its age alone: many
/// messages of a day grow too old within a minute.
const AGED: Duration = Duration::from_secs(if cfg!(test) {
    1
} else {
    60
});
/// Without any session on other computers, Sheprd is asked again twice as
/// late each time, up to this many times: one may connect while the map shows.
const DOUBLED: u32 = 4;
/// The longest string of a board: views take 1 MiB in one.
const PART: usize = 900 << 10;

pub fn native() -> Box<dyn Native> {
    Box::new(Runs::default())
}

enum Heard {
    /// A log changed.
    Changed,
    Look {
        origin: Origin,
        from: String,
        days: i64,
        /// It asks what was said, not when each worked.
        talk: bool,
    },
    /// This mod looks no longer.
    Leave {
        origin: Origin,
        from: String,
    },
    /// What Sheprd knows of the other computers, if it can tell.
    Peers(Option<Vec<Peer>>),
    Stop,
}

#[derive(Default)]
struct Runs {
    readers: Mods,
    inbox: Option<Sender<Heard>>,
}

impl Native for Runs {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.readers = Mods::from_settings(host.settings(), "readers");
        let home = std::env::home_dir().ok_or("there is no home folder")?;
        let (inbox, heard) = mpsc::channel();
        let (host, changes) = (host.clone(), inbox.clone());
        host.publish_json(&json!({ "available": true }));
        thread::Builder::new()
            .name("runs".to_owned())
            .spawn(move || serve(&host, &heard, changes, Logs::new(&home), Peers::sheprd()))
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
        let Some(look) = message.get("look").and_then(Value::as_bool) else {
            return;
        };
        if !self.readers.allows(from) {
            let why = "providers/runs does not list this mod in `readers`";
            send(
                host,
                host.origin(),
                from,
                &json!({ "runs": { "error": why } }),
            );
            return;
        }
        let heard = if look {
            let talk = message["talk"].as_bool().unwrap_or(false);
            let usual = if talk {
                TALK_DAYS
            } else {
                DAYS
            };
            Heard::Look {
                origin: host.origin(),
                from: from.to_owned(),
                days: message["days"]
                    .as_i64()
                    .unwrap_or(usual)
                    .clamp(1, MOST_DAYS),
                talk,
            }
        } else {
            Heard::Leave {
                origin: host.origin(),
                from: from.to_owned(),
            }
        };
        if let Some(inbox) = &self.inbox {
            let _ = inbox.send(heard);
        }
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        if let Some(inbox) = &self.inbox {
            let _ = inbox.send(Heard::Stop);
        }
    }
}

fn send(host: &Handle, origin: Origin, to: &str, message: &Value) {
    host.send_to_origin(origin, to, from_json(message).unwrap_or(Data::Nil));
}

/// A mod that looked, and whether it was told since that there is more.
struct Looker {
    origin: Origin,
    name: String,
    told: bool,
    /// It shows the map, not what was said.
    map: bool,
    /// When what was said is old though no log changed, if ever.
    until: Option<Instant>,
}

fn serve(
    host: &Handle,
    heard: &Receiver<Heard>,
    changes: Sender<Heard>,
    mut logs: Logs,
    mut peers: Peers,
) {
    // Watched only once someone looked.
    let mut watch: Option<Watch> = None;
    let mut lookers: Vec<Looker> = Vec::new();
    let mut said = Said::default();
    let mut stale = 0_u64;
    let mut looked = Instant::now();
    let mut working = false;
    // The days last asked for, and the times Sheprd told of no one since.
    let mut asked = (DAYS, Instant::now(), 0_u32);
    // When to say that something changed.
    let mut due: Option<Instant> = None;
    loop {
        let waits = due.or_else(|| {
            let waiting = || lookers.iter().filter(|looker| !looker.told);
            let aged = waiting().filter_map(|looker| looker.until).min();
            let (_, last, times) = asked;
            let again = waiting().any(|looker| looker.map).then(|| {
                if working || peers.any() {
                    last + WORKING
                } else {
                    last + peers.every() * 2_u32.pow(times.min(DOUBLED))
                }
            });
            aged.into_iter().chain(again).min()
        });
        let next = match waits {
            Some(at) => match heard.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(next) => Some(next),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match heard.recv() {
                Ok(next) => Some(next),
                Err(_) => return,
            },
        };
        match next {
            Some(Heard::Stop) => return,
            Some(Heard::Changed) => {
                if due.is_none() && lookers.iter().any(|looker| !looker.told) {
                    due = Some(Instant::now().max(looked + REST));
                }
            },
            Some(Heard::Peers(answer)) => {
                let news = peers.hear(answer, now());
                peers.rest(&changes);
                if news && lookers.iter().any(|looker| !looker.told) {
                    due = Some(Instant::now());
                }
            },
            Some(Heard::Leave { origin, from }) => {
                lookers.retain(|looker| looker.name != from || looker.origin != origin);
            },
            Some(Heard::Look {
                origin,
                from,
                days,
                talk,
            }) => {
                if watch.is_none() {
                    watch = Watch::new(&logs.roots(), changes.clone());
                }
                // An agent may have been installed since.
                if let Some(watch) = &mut watch {
                    watch.follow();
                }
                let now = now();
                let (told, lasts) = if talk {
                    let told = said.write(&mut logs, now, days);
                    let message =
                        json!({ "runs": { "talk": parts(&told.text), "messages": told.messages } });
                    (message, told.lasts.map(|lasts| lasts.max(AGED)))
                } else {
                    logs.read(now - days * 86_400_000);
                    let made = board::write(&logs, &peers, now, days);
                    working = made.working;
                    let message = json!({ "runs": {
                        "board": parts(&made.text),
                        "sessions": made.sessions,
                        "hosts": made.hosts,
                    } });
                    (message, None)
                };
                looked = Instant::now();
                lookers.retain(|looker| looker.name != from || looker.origin != origin);
                // What was due is on this one's board, and news to the others.
                if due.take().is_some() {
                    tell(host, &mut lookers, &mut stale);
                }
                send(host, origin, &from, &told);
                lookers.push(Looker {
                    origin,
                    name: from,
                    told: false,
                    map: !talk,
                    until: lasts.map(|lasts| looked + lasts),
                });
                // Only the map shows other computers.
                if !talk {
                    peers.look(days, &changes);
                    asked = (days, Instant::now(), 0);
                }
            },
            // Nothing here changed: only the others may have.
            None if due.is_none() && !working && !peers.any() && !aged(&lookers) => {
                let (days, _, times) = asked;
                peers.look(days, &changes);
                asked = (days, Instant::now(), times + 1);
            },
            // It is time to tell.
            None => {
                due = None;
                tell(host, &mut lookers, &mut stale);
            },
        }
    }
}

/// Whether what was said is old for one that waits.
fn aged(lookers: &[Looker]) -> bool {
    let now = Instant::now();
    let mut waiting = lookers.iter().filter(|looker| !looker.told);
    waiting.any(|looker| looker.until.is_some_and(|until| until <= now))
}

/// Says to each that looked, once, that there is more.
fn tell(host: &Handle, lookers: &mut [Looker], stale: &mut u64) {
    *stale += 1;
    for looker in lookers.iter_mut().filter(|looker| !looker.told) {
        looker.told = true;
        let note = json!({ "runs_stale": *stale });
        send(host, looker.origin, &looker.name, &note);
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0))
}

/// `text` in pieces of [`PART`] at most.
fn parts(mut text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    while text.len() > PART {
        let (part, rest) = text.split_at(text.floor_char_boundary(PART));
        parts.push(part);
        text = rest;
    }
    parts.push(text);
    parts
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
