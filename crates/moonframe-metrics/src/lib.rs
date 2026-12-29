//! The `metrics` native provider, of Simple's Metrics plugin: the tokens and
//! turns of the app's own chats, the memory it uses, and the actions the user
//! takes most, over time.
//!
//! `{ look = true, range = "24h" | "7d" | "30d" }` answers `{ metrics = .. }`,
//! what [`page::write`] makes, and again after each look at the memory, until
//! `{ look = false }`, or until its window closes. Only the mods in `[settings]
//! readers` are answered, and nothing is published but `{ available }`, with an
//! `error` when it cannot start.
//!
//! - Tokens and turns come from the logs Claude Code, Codex and Pi keep, of the
//!   chats the `chat` provider saved. Only counts, times and models are kept
//!   of them, in memory. They are read once the page asks.
//! - Memory has no log, so it is looked at every [`EVERY`] while the app runs,
//!   and kept in a database of its own ([`store`]).
//! - Actions come from the app's activity log, which has their names and
//!   nothing the user typed.
//!
//! All of it happens on one thread of its own.

// keep-sorted start
mod chats;
mod logs;
mod memory;
mod page;
mod store;
// keep-sorted end

use {
    logs::Logs,
    memory::Looks,
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, Origin, from_json, owner, to_json},
    moonkit_tokens::Range,
    serde_json::{Value, json},
    std::{
        path::PathBuf,
        sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
        thread,
        time::{Duration, Instant},
    },
    store::Store,
};

/// How often the memory is looked at.
const EVERY: Duration = Duration::from_secs(5 * 60);
/// The first look, once the app has started.
const FIRST: Duration = Duration::from_secs(30);

/// The app's own files this reads and writes.
pub struct Places {
    /// The app's activity log, only read.
    pub activity: PathBuf,
    /// This provider's own database.
    pub store: PathBuf,
}

pub fn native(places: Places) -> Box<dyn Native> {
    Box::new(Metrics {
        places: Some(places),
        readers: Mods::default(),
        inbox: None,
    })
}

struct Metrics {
    /// Taken by the thread as it starts.
    places: Option<Places>,
    readers: Mods,
    inbox: Option<Sender<Heard>>,
}

enum Heard {
    Look(Looker),
    /// This mod looks no longer.
    Leave {
        origin: Origin,
        name: String,
    },
    /// This window closed, and no mod in it could say so.
    Closed(Origin),
    Stop,
}

/// A mod that shows the page. What it draws may ask for it, and it is answered.
struct Looker {
    origin: Origin,
    name: String,
    range: Range,
}

impl Native for Metrics {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.readers = Mods::from_settings(host.settings(), "readers");
        // The page says why there is nothing: a provider that failed has
        // nothing published, as one left out of the build.
        let shared = match self.begin(host) {
            Ok(()) => json!({ "available": true }),
            Err(error) => {
                tracing::warn!("metrics: cannot start: {error}");
                json!({ "available": false, "error": error })
            },
        };
        host.publish_json(&shared);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        // From the app itself.
        if from.is_empty() {
            if message["closed"] == true {
                self.tell(Heard::Closed(host.origin()));
            }
            return;
        }
        let Some(look) = message.get("look").and_then(Value::as_bool) else {
            return;
        };
        if !self.readers.allows(from) {
            let why = "providers/metrics does not list this mod in `readers`";
            return send(host, host.origin(), from, &json!({ "error": why }));
        }
        let (origin, name) = (host.origin(), owner(from).to_owned());
        if !look {
            return self.tell(Heard::Leave { origin, name });
        }
        let range = message["range"].as_str().and_then(|name| name.parse().ok());
        self.tell(Heard::Look(Looker {
            origin,
            name,
            range: range.unwrap_or(Range::Week),
        }));
    }
}

impl Metrics {
    /// Starts the thread that does it all.
    fn begin(&mut self, host: &Handle) -> Result<(), String> {
        let home = std::env::home_dir().ok_or("there is no home folder")?;
        let places = self.places.take().ok_or("it was started before")?;
        let store = Store::open(&places.store).map_err(|error| error.to_string())?;
        let mut worker = Worker {
            host: host.clone(),
            chats: chats::file(&home),
            activity: places.activity,
            logs: Logs::new(&home),
            looks: Looks::new(),
            store,
            lookers: Vec::new(),
        };
        let (inbox, heard) = mpsc::channel();
        thread::Builder::new()
            .name("metrics".to_owned())
            .spawn(move || worker.serve(&heard))
            .map_err(|error| error.to_string())?;
        self.inbox = Some(inbox);
        Ok(())
    }

    fn tell(&self, heard: Heard) {
        if let Some(inbox) = &self.inbox {
            let _ = inbox.send(heard);
        }
    }
}

impl Drop for Metrics {
    fn drop(&mut self) {
        self.tell(Heard::Stop);
    }
}

fn send(host: &Handle, origin: Origin, to: &str, metrics: &Value) {
    let message = from_json(&json!({ "metrics": metrics }));
    host.send_to_origin(origin, to, message.unwrap_or(Data::Nil));
}

struct Worker {
    host: Handle,
    /// Where the `chat` provider saves the chats.
    chats: PathBuf,
    activity: PathBuf,
    logs: Logs,
    looks: Looks,
    store: Store,
    lookers: Vec<Looker>,
}

impl Worker {
    fn serve(&mut self, heard: &Receiver<Heard>) {
        let mut next = Instant::now() + FIRST;
        loop {
            match heard.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Heard::Look(looker)) => {
                    self.leave(looker.origin, &looker.name);
                    self.look();
                    next = Instant::now() + EVERY;
                    self.answer(&looker);
                    self.lookers.push(looker);
                },
                Ok(Heard::Leave { origin, name }) => self.leave(origin, &name),
                Ok(Heard::Closed(origin)) => self.lookers.retain(|looker| looker.origin != origin),
                Err(RecvTimeoutError::Timeout) => {
                    self.look();
                    next = Instant::now() + EVERY;
                    for looker in &std::mem::take(&mut self.lookers) {
                        self.answer(looker);
                        self.lookers.push(Looker {
                            name: looker.name.clone(),
                            ..*looker
                        });
                    }
                },
                Ok(Heard::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn leave(&mut self, origin: Origin, name: &str) {
        self.lookers
            .retain(|looker| looker.origin != origin || looker.name != name);
    }

    /// Keeps the memory in use now, and which chats there are: one the user
    /// deletes later still counts.
    fn look(&mut self) {
        let now = page::now();
        let saved = chats::read(&self.chats, now);
        for (agent, folder) in &saved.folders {
            // What the user set for the agents it starts: only where its logs
            // are is looked at.
            let set = moonframe_env::for_launch(Some(folder), Some(agent));
            self.logs.also(agent, folder, &set);
        }
        let memory = self.looks.look(&saved.programs);
        let kept = self.store.keep(now, memory.as_ref(), &saved.chats);
        if let Err(error) = kept {
            tracing::warn!("metrics: cannot save: {error}");
        }
    }

    fn answer(&mut self, looker: &Looker) {
        let told = page::write(
            looker.range,
            page::now(),
            page::offset(),
            &mut self.logs,
            &self.store,
            &self.activity,
        );
        let told = told.unwrap_or_else(|error| json!({ "error": error.to_string() }));
        send(&self.host, looker.origin, &looker.name, &told);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
