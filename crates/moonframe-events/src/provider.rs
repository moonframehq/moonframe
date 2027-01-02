//! The provider: the log on its own thread, the app's Settings and its
//! agents' tools beside it.

use {
    crate::{
        consent::Consent,
        desk::{Desk, Job, Tool, unavailable},
        engine::Engine,
        signed::Account,
        time,
        told::{self, SERVICE},
    },
    moonframe_connections::{Act, Added, Connection, Service, Who, shared},
    moonframe_core::Data,
    moonframe_provider::native::{Host, enter},
    moonframe_providers::{
        Handle, Mods, Native,
        mcp::socket::{self, Listening},
        to_json,
    },
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        rc::Rc,
        sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
        time::Duration,
    },
};

/// Where agents' tools ask, and the socket behind it, while there is
/// something to read.
static SOCKET: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);
/// How long Settings waits for the provider's thread, which may itself wait
/// for the keyring.
const LISTS: Duration = Duration::from_secs(5);
const ACTS: Duration = Duration::from_secs(60);
/// How often a log that could not be opened is tried again.
const TRIES: Duration = Duration::from_secs(60);

/// Where `moonframe mcp events` asks, while the user has connected anything.
pub fn socket() -> Option<PathBuf> {
    SOCKET.lock().ok()?.as_ref().map(|(path, _)| path.clone())
}

pub fn native() -> Box<dyn Native> {
    let (jobs, inbox) = mpsc::channel();
    let (read, answers) = mpsc::channel();
    Box::new(Events {
        desk: None,
        problem: None,
        jobs,
        inbox,
        read,
        answers,
        added: None,
        listening: None,
        connected: None,
    })
}

/// Answers the engine's host calls through the provider's [`Handle`].
struct Calls(Handle);

impl Host for Calls {
    fn log(&self, message: &str) {
        tracing::info!("events: {}", moonframe_core::printable(message));
    }

    fn system_load(&self) -> Result<String, String> {
        Err("not asked for".to_owned())
    }

    fn host_call(&self, capability: &str, method: &str, args: &str) -> Result<String, String> {
        self.0.host_call(capability, method, args)
    }
}

fn entered<R>(host: &Handle, call: impl FnOnce() -> R) -> R {
    enter(Rc::new(Calls(host.clone())), call)
}

struct Events {
    desk: Option<Desk>,
    /// Why there is no log: its store or the keyring can't be read.
    problem: Option<String>,
    jobs: mpsc::Sender<Job>,
    inbox: mpsc::Receiver<Job>,
    /// Answers read with the user's GitHub account.
    read: mpsc::Sender<Value>,
    answers: mpsc::Receiver<Value>,
    /// In the app's connections while it runs.
    added: Option<Added>,
    listening: Option<Listening>,
    /// What `app.events` last said.
    connected: Option<bool>,
}

impl Drop for Events {
    fn drop(&mut self) {
        self.offer(false);
        if let Some(desk) = &mut self.desk {
            desk.stop();
        }
    }
}

impl Native for Events {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.open(host);
        let settings = Settings {
            jobs: Mutex::new(self.jobs.clone()),
            host: host.clone(),
        };
        self.added = Some(shared().add(SERVICE, settings));
        // Agents go without it where they can't ask, but windows do not.
        match listen(host, self.jobs.clone()) {
            Ok(listening) => self.listening = Some(listening),
            Err(error) => tracing::warn!("agents cannot read the events: {error}"),
        }
        self.tick(host);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.desk.as_ref().is_none_or(Desk::needs_tick)
    }

    fn next_tick(&self) -> Option<Duration> {
        self.desk.is_none().then_some(TRIES)
    }

    fn tick(&mut self, host: &Handle) {
        if self.desk.is_none() {
            self.open(host);
        }
        self.go_on(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        let Some(desk) = &mut self.desk else {
            if !from.is_empty() {
                host.send(
                    from,
                    unavailable(self.problem.as_deref().unwrap_or_default()),
                );
            }
            return;
        };
        let now = time::now();
        entered(host, || {
            if !from.is_empty() {
                desk.heard(from, host.origin(), &message, now);
            } else if let Some(told) = message.get("http") {
                // Only the app itself has no name: no mod passes for a server.
                desk.engine.answered(told, now);
            }
        });
        self.go_on(host);
    }
}

impl Events {
    /// Opens the log, unless what keeps it can't be read.
    fn open(&mut self, host: &Handle) {
        let settings = to_json(host.settings());
        let relay = settings["relay"]
            .as_str()
            .unwrap_or("sfo3.relay.sheprd.org");
        let github = Box::new(Account {
            service: "github",
            told: Mutex::new(self.read.clone()),
            wake: host.clone(),
        });
        match entered(host, || Engine::start(relay, github)) {
            Ok(engine) => {
                let ask = Arc::new(|who: &Who, settled: &Arc<AtomicBool>| {
                    shared().ask_unless(&told::question(who), settled)
                });
                let consent =
                    Consent::read(answers_file(), Box::new(|name| shared().identity(name)));
                self.desk = Some(Desk::new(
                    host.clone(),
                    engine,
                    consent,
                    Mods::from_settings(host.settings(), "accounts"),
                    self.jobs.clone(),
                    ask,
                    Box::new(|| shared().withdraw()),
                    Box::new(|| shared().changed()),
                ));
                self.problem = None;
            },
            Err(error) => {
                tracing::warn!("events: the log can't be read: {error}");
                self.problem = Some(error);
            },
        }
    }

    fn go_on(&mut self, host: &Handle) {
        let now = time::now();
        let jobs: Vec<Job> = self.inbox.try_iter().collect();
        let answers: Vec<Value> = self.answers.try_iter().collect();
        let Some(desk) = &mut self.desk else {
            let why = self.problem.clone().unwrap_or_default();
            jobs.into_iter().for_each(|job| refuse(job, &why));
            self.publish(host, false);
            return;
        };
        entered(host, || {
            for told in answers {
                desk.engine.answered(&told, now);
            }
            for job in jobs {
                desk.take(job);
            }
            desk.go_on(now);
        });
        let connected = !desk.engine.sources.is_empty();
        self.publish(host, connected);
    }

    /// Every mod reads `app`, so it says only whether there is anything.
    fn publish(&mut self, host: &Handle, connected: bool) {
        if self.connected == Some(connected) {
            return;
        }
        self.connected = Some(connected);
        host.publish_json(&json!({ "connected": connected }));
        self.offer(connected);
    }

    /// New chats have the tools only once there is something to read.
    fn offer(&self, yes: bool) {
        let (Some(listening), Ok(mut socket)) = (&self.listening, SOCKET.lock()) else {
            return;
        };
        if yes {
            *socket = Some((listening.path().to_owned(), listening.own().to_owned()));
        } else if (socket.as_ref()).is_some_and(|(_, own)| own == listening.own()) {
            *socket = None;
        }
    }
}

/// Answers a job while there is no log.
fn refuse(job: Job, why: &str) {
    let why = || why.to_owned();
    match job {
        Job::Act(_, _, reply) => drop(reply.send(Err(why()))),
        Job::Answered(..) => {},
        Job::Disk(_, reply) => drop(reply.send(None)),
        Job::List(reply) => drop(reply.send(Err(why()))),
        Job::Tool(_, reply) => drop(reply.send(Err(why()))),
    }
}

/// The sources, as the app's connections have them.
struct Settings {
    jobs: Mutex<mpsc::Sender<Job>>,
    host: Handle,
}

impl Settings {
    fn ask<T>(
        &self,
        wait: Duration,
        job: impl FnOnce(mpsc::Sender<T>) -> Job,
    ) -> Result<T, String> {
        let (reply, told) = mpsc::channel();
        let jobs = self.jobs.lock().map_err(|_| "it stopped")?.clone();
        jobs.send(job(reply)).map_err(|_| "it stopped")?;
        self.host.wake();
        told.recv_timeout(wait)
            .map_err(|_| "The events do not answer.".to_owned())
    }
}

impl Service for Settings {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        self.ask(LISTS, Job::List)?
    }

    fn act(&self, id: &str, act: Act) -> Result<(), String> {
        self.ask(ACTS, |reply| Job::Act(id.to_owned(), act, reply))?
    }

    fn disk(&self, id: &str) -> Option<u64> {
        self.ask(LISTS, |reply| Job::Disk(id.to_owned(), reply))
            .ok()?
    }
}

/// Where the app's answers are kept: each app has a state folder of its own,
/// and each of its profiles a file there.
fn answers_file() -> PathBuf {
    moonframe_packages::paths::state_dir().join(match moonframe_providers::profile() {
        Some(profile) => format!("events-{profile}.json"),
        None => "events.json".to_owned(),
    })
}

/// Where agents ask: a name that stays the same across launches, as chats,
/// and the tools in them, outlive the app, and that two apps or profiles
/// with one provider folder do not share.
fn address(provider: &Path, answers: &Path) -> PathBuf {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    (provider, answers).hash(&mut hasher);
    socket::address(&format!("events-{:016x}.sock", hasher.finish()))
}

fn listen(host: &Handle, jobs: mpsc::Sender<Job>) -> Result<Listening, String> {
    let (jobs, wake) = (Mutex::new(jobs), host.clone());
    let path = address(host.dir(), &answers_file());
    socket::serve(&path, "events", move |line| {
        let told = serde_json::from_str::<Tool>(line)
            .map_err(|error| error.to_string())
            .and_then(|tool| {
                let (reply, told) = mpsc::channel();
                let jobs = jobs.lock().map_err(|_| "it stopped")?.clone();
                jobs.send(Job::Tool(tool, reply))
                    .map_err(|_| "it stopped")?;
                wake.wake();
                told.recv().map_err(|_| "it stopped".to_owned())?
            });
        match told {
            Ok(text) => json!({ "text": text }),
            Err(error) => json!({ "error": error }),
        }
        .to_string()
    })
}
