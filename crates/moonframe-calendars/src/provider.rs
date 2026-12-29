//! The provider: passes what mods and agents ask to the thread that reads.

use {
    crate::{
        consent::{Consent, Who},
        events::Source,
        sample::Sample,
        worker::{self, Job, Message, Tool, Worker},
    },
    moonframe_connections::{Act, Added, Connection, Question, Service, shared},
    moonframe_core::Data,
    moonframe_providers::{
        Handle, Native,
        mcp::socket::{self, Listening},
    },
    serde_json::json,
    std::{
        path::{Path, PathBuf},
        sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
        thread,
        time::Duration,
    },
};

/// Where agents' tools ask, and the socket behind it, while the provider
/// listens.
static SOCKET: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);

/// Where `moonframe mcp calendars` asks, while an app here has the provider
/// and can answer.
pub fn socket() -> Option<PathBuf> {
    SOCKET.lock().ok()?.as_ref().map(|(path, _)| path.clone())
}

pub fn native() -> Box<dyn Native> {
    Box::new(Calendars::default())
}

/// Listens while it is there: removing the provider ends what agents could
/// ask, of the chats already running too.
#[derive(Default)]
struct Calendars {
    jobs: Option<mpsc::Sender<Job>>,
    /// In the app's connections while it runs.
    added: Option<Added>,
    listening: Option<Listening>,
    problem: Option<String>,
}

impl Drop for Calendars {
    fn drop(&mut self) {
        if let Some(listening) = &self.listening
            && let Ok(mut socket) = SOCKET.lock()
            && socket
                .as_ref()
                .is_some_and(|(_, own)| own == listening.own())
        {
            *socket = None;
        }
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::Quit);
        }
    }
}

impl Native for Calendars {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let sample = host.settings().get("sample") == Some(&true.into());
        if let Err(error) = usable(sample).and_then(|()| self.serve(host, sample)) {
            self.problem = Some(error);
        }
        host.publish_json(&match &self.problem {
            None => json!({ "available": true }),
            Some(error) => json!({ "available": false, "error": error }),
        });
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // The host's own news, such as which project a terminal is in.
        if from.is_empty() {
            return;
        }
        let problem = match (&self.jobs, &self.problem) {
            (Some(jobs), None) => {
                match serde_json::from_value::<Message>(moonframe_providers::to_json(&message)) {
                    Ok(msg) => {
                        let _ = jobs.send(Job::Heard {
                            from: from.to_owned(),
                            origin: host.origin(),
                            msg,
                        });
                        return;
                    },
                    Err(error) => error.to_string(),
                }
            },
            (_, problem) => problem.clone().unwrap_or_default(),
        };
        let told = Data::map([
            ("state", Data::from("unavailable")),
            ("error", problem.into()),
        ]);
        host.send(from, Data::map([("calendar", told)]));
    }
}

impl Calendars {
    fn serve(&mut self, host: &Handle, sample: bool) -> Result<(), String> {
        let (jobs, inbox) = mpsc::channel();
        let file = answers_file();
        let address = address(host.dir(), &file);
        let (own, on) = (jobs.clone(), host.clone());
        thread::Builder::new()
            .name("calendars".to_owned())
            .spawn(move || {
                let source = source(sample, own.clone());
                let ask = Arc::new(|who: &Who, settled: &Arc<AtomicBool>| {
                    shared().ask_unless(&question(who), settled)
                });
                let consent = Consent::read(file, Box::new(|name| shared().identity(name)));
                let withdraw = Box::new(|| shared().withdraw());
                let tell = Box::new(|| shared().changed());
                Worker::new(on, own, source, consent, ask, withdraw, tell).run(&inbox);
            })
            .map_err(|error| format!("cannot read calendars: {error}"))?;
        self.jobs = Some(jobs.clone());
        self.added = Some(shared().add(SERVICE, Calendar(Mutex::new(jobs.clone()))));
        // Agents go without it where they can't ask, but mods do not.
        match listen(&address, jobs) {
            Ok(listening) => {
                if let Ok(mut socket) = SOCKET.lock() {
                    *socket = Some((listening.path().to_owned(), listening.own().to_owned()));
                }
                self.listening = Some(listening);
            },
            Err(error) => tracing::warn!("agents cannot read the calendars: {error}"),
        }
        Ok(())
    }
}

const SERVICE: &str = "calendars";
/// How long Settings waits for the thread that reads, which may itself wait
/// for the user to answer macOS.
const LISTS: Duration = Duration::from_secs(5);
const ACTS: Duration = Duration::from_secs(150);

/// The calendars, as the app's connections have them.
struct Calendar(Mutex<mpsc::Sender<Job>>);

impl Calendar {
    fn ask<T>(
        &self,
        wait: Duration,
        job: impl FnOnce(mpsc::Sender<T>) -> Job,
    ) -> Result<T, String> {
        let (reply, told) = mpsc::channel();
        let jobs = self.0.lock().map_err(|_| "it stopped")?.clone();
        jobs.send(job(reply)).map_err(|_| "it stopped")?;
        told.recv_timeout(wait).map_err(|error| match error {
            mpsc::RecvTimeoutError::Timeout => {
                "The calendars take long to answer. macOS may be waiting for you.".to_owned()
            },
            mpsc::RecvTimeoutError::Disconnected => "it stopped".to_owned(),
        })
    }
}

impl Service for Calendar {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        self.ask(LISTS, Job::List).map(|calendar| vec![calendar])
    }

    fn act(&self, _id: &str, act: Act) -> Result<(), String> {
        self.ask(ACTS, |reply| Job::Act(act, reply))?
    }

    /// Only who may read them: the events stay in the Calendar app.
    fn disk(&self, _id: &str) -> Option<u64> {
        Some(moonframe_packages::space::used(&answers_file()))
    }
}

fn question(who: &Who) -> Question {
    Question {
        service: SERVICE.to_owned(),
        id: worker::ID.to_owned(),
        kind: worker::KIND.to_owned(),
        title: worker::TITLE.to_owned(),
        icon: worker::ICON.to_owned(),
        color: Some(worker::COLOR.to_owned()),
        what: "your calendars".to_owned(),
        promise: "It can't change your events.".to_owned(),
        who: who.clone().into(),
    }
}

fn usable(sample: bool) -> Result<(), String> {
    if sample {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if crate::mac::bundled() {
        return Ok(());
    }
    Err(if cfg!(target_os = "macos") {
        "macOS lets only an app bundle read the calendars"
    } else {
        "only macOS has calendars to read so far"
    }
    .to_owned())
}

#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
fn source(sample: bool, jobs: mpsc::Sender<Job>) -> Box<dyn Source> {
    #[cfg(target_os = "macos")]
    if !sample {
        return Box::new(crate::mac::Mac::new(jobs));
    }
    Box::new(Sample)
}

/// Where the app's answers are kept: each app has a state folder of its own,
/// and each of its profiles a file there.
fn answers_file() -> PathBuf {
    moonframe_packages::paths::state_dir().join(match moonframe_providers::profile() {
        Some(profile) => format!("calendars-{profile}.json"),
        None => "calendars.json".to_owned(),
    })
}

/// Where agents ask: a name that stays the same across launches, as chats,
/// and the tools in them, outlive the app. Two apps or profiles may run the
/// provider of one folder, so the name has whose answers count in it: an
/// agent of one never reaches the other.
fn address(provider: &Path, answers: &Path) -> PathBuf {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    (provider, answers).hash(&mut hasher);
    socket::address(&format!("calendars-{:016x}.sock", hasher.finish()))
}

fn listen(path: &Path, jobs: mpsc::Sender<Job>) -> Result<Listening, String> {
    let jobs = Mutex::new(jobs);
    socket::serve(path, "calendars", move |line| {
        let told = serde_json::from_str::<Tool>(line)
            .map_err(|error| error.to_string())
            .and_then(|tool| {
                let (reply, told) = mpsc::channel();
                let jobs = jobs.lock().map_err(|_| "it stopped")?.clone();
                jobs.send(Job::Tool(tool, reply))
                    .map_err(|_| "it stopped")?;
                told.recv().map_err(|_| "it stopped".to_owned())?
            });
        match told {
            Ok(text) => json!({ "text": text }),
            Err(error) => json!({ "error": error }),
        }
        .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_that_share_a_provider_folder_have_their_own_address() {
        let provider = Path::new("/app/providers/calendars");
        let at = |answers: &str| address(provider, Path::new(answers));
        assert_ne!(
            at("/state/calendars.json"),
            at("/state/calendars-simple.json")
        );
        assert_ne!(at("/state/calendars.json"), at("/other/calendars.json"));
        assert_eq!(at("/state/calendars.json"), at("/state/calendars.json"));
    }
}
