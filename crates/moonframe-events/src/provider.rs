//! The provider: passes what mods ask to the thread that keeps the events.

use {
    crate::{
        engine::{Engine, Live, Out},
        file,
        store::Store,
    },
    moonframe_core::Data,
    moonframe_providers::{Handle, Native, Origin, from_json, to_json},
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{
            Mutex, PoisonError,
            mpsc::{self, RecvTimeoutError},
        },
        thread::{self, JoinHandle},
        time::Duration,
    },
};

pub fn native() -> Box<dyn Native> {
    Box::new(Events::new(file()))
}

/// The followers running as a provider stopped, by its file: the app replaces
/// a provider whose folder changed, and its mods do not follow again.
static LEFT: Mutex<Vec<(PathBuf, Vec<Live>)>> = Mutex::new(Vec::new());

enum Job {
    /// From whom, of which package, in which window, and what.
    Heard(String, Option<String>, Origin, Value),
    Quit,
}

struct Events {
    file: PathBuf,
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    problem: Option<String>,
}

impl Events {
    fn new(file: PathBuf) -> Self {
        Self {
            file,
            jobs: None,
            thread: None,
            problem: None,
        }
    }

    fn serve(&mut self, host: &Handle) -> Result<(), String> {
        let store = Store::open(&self.file, now())?;
        let engine = Engine::new(store, take(&self.file));
        let (jobs, inbox) = mpsc::channel();
        let (host, file) = (host.clone(), self.file.clone());
        let thread = thread::Builder::new()
            .name("events".to_owned())
            .spawn(move || run(&host, engine, &inbox, file))
            .map_err(|error| format!("cannot keep the events: {error}"))?;
        self.jobs = Some(jobs);
        self.thread = Some(thread);
        Ok(())
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        if let Some(jobs) = self.jobs.take() {
            let _ = jobs.send(Job::Quit);
        }
        // What was asked before is done first, and the next one of this
        // provider finds the followers.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Native for Events {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.problem = self.serve(host).err();
        // Published even so: only a provider that did is told of windows.
        host.publish_json(&match &self.problem {
            Some(problem) => json!({ "available": false, "error": problem }),
            None => json!({ "available": true }),
        });
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let mut message = to_json(&message);
        // The app says whose mod asks, with what it asks.
        let package = message["by"]["package"].as_str().map(str::to_owned);
        let message = if from.is_empty() {
            message
        } else {
            message.get_mut("msg").map(Value::take).unwrap_or_default()
        };
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::Heard(from.to_owned(), package, host.origin(), message));
            return;
        }
        if from.is_empty() {
            return;
        }
        let mut answer = json!({ "ok": false, "error": self.problem });
        if let Some(id) = message.get("id") {
            answer["id"] = id.clone();
        }
        if let Some(action) = ["publish", "follow", "ack", "unfollow"]
            .into_iter()
            .find(|action| message.get(action).is_some())
        {
            answer["events"] = json!(action);
        }
        tell(host, Out {
            origin: host.origin(),
            to: from.to_owned(),
            message: answer,
        });
    }
}

/// Sleeps until a message comes or an event is due again.
fn run(host: &Handle, mut engine: Engine, inbox: &mpsc::Receiver<Job>, file: PathBuf) {
    loop {
        let (news, next) = engine.due(now());
        for out in news {
            tell(host, out);
        }
        let job = match next {
            Some(next) => {
                let wait = u64::try_from(next - now()).unwrap_or(0);
                inbox.recv_timeout(Duration::from_secs(wait))
            },
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match job {
            Ok(Job::Heard(from, package, origin, message)) => {
                if let Some(answer) =
                    engine.heard(&from, package.as_deref(), origin, &message, now())
                {
                    tell(host, answer);
                }
            },
            Err(RecvTimeoutError::Timeout) => {},
            Ok(Job::Quit) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
    left.retain(|(of, _)| *of != file);
    left.push((file, engine.into_live()));
}

fn take(file: &Path) -> Vec<Live> {
    let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
    let at = left.iter().position(|(of, _)| of == file);
    at.map(|at| left.swap_remove(at).1).unwrap_or_default()
}

fn tell(host: &Handle, out: Out) {
    match from_json(&out.message) {
        Ok(message) => host.send_to_origin(out.origin, &out.to, message),
        Err(problem) => host.fail(problem.to_string()),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
#[path = "provider/plugins_tests.rs"]
mod plugins_tests;
#[cfg(test)]
#[path = "provider/tests.rs"]
mod tests;
