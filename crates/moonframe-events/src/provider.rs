//! The provider: passes what mods ask to the thread that keeps the events.

use {
    crate::{
        engine::{Engine, Live, Out},
        file,
        log::{Log, Look, Page},
        packages::Packages,
        store::Store,
    },
    moonframe_bell::Bell,
    moonframe_core::Data,
    moonframe_providers::{Handle, Native, Origin, from_json, to_json},
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, RecvTimeoutError},
        },
        thread::{self, JoinHandle},
        time::Duration,
    },
};

pub fn native() -> Box<dyn Native> {
    Box::new(Events::new(file()))
}

/// The followers running and the pages that show the log as a provider stopped,
/// by its file: the app replaces a provider whose folder changed, and its mods
/// do not ask again.
static LEFT: Mutex<Vec<(PathBuf, Left)>> = Mutex::new(Vec::new());

type Left = (Vec<Live>, Vec<Page>);

enum Job {
    /// From whom, of which package, in which window, and what.
    Heard(String, Option<String>, Origin, Value),
    /// Another copy of the app published something.
    Others,
    /// A page of the app's own, in which window, shows every event, or stops.
    Show(String, Origin, Value),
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
        let mut store = Store::open(&self.file, now())?;
        // Read only if a plugin ever published here.
        let mut packages = None;
        let on = |package: &str| {
            let packages = packages.get_or_insert_with(|| {
                let mut packages = Packages::of_this_app();
                packages.changed();
                packages
            });
            packages.has(package)
        };
        if let Err(problem) = store.sweep(on, now()) {
            tracing::warn!("{problem}");
        }
        let (live, pages) = take(&self.file);
        let engine = Engine::new(store, live);
        let (jobs, inbox) = mpsc::channel();
        let (host, file) = (host.clone(), self.file.clone());
        let others = Others::new(&file, jobs.clone());
        let thread = thread::Builder::new()
            .name("events".to_owned())
            .spawn(move || {
                let log = Some(pages).filter(|pages| !pages.is_empty());
                let log = log.and_then(|pages| Log::start(&host, file.clone(), pages));
                run(&host, engine, &inbox, file, others, log);
            })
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
        // Whether it is a page of the app's own, only the app says. Any may stop.
        let show = &message["msg"]["show"];
        let shows = *show == false || (!show.is_null() && message["by"]["app"] == true);
        let message = if from.is_empty() {
            message
        } else {
            message.get_mut("msg").map(Value::take).unwrap_or_default()
        };
        if let Some(jobs) = &self.jobs {
            let (from, origin) = (from.to_owned(), host.origin());
            let _ = jobs.send(if shows {
                Job::Show(from, origin, message)
            } else {
                Job::Heard(from, package, origin, message)
            });
            return;
        }
        if from.is_empty() {
            return;
        }
        if shows {
            tell(host, Out {
                origin: host.origin(),
                to: from.to_owned(),
                message: json!({ "log": { "error": self.problem } }),
                package: None,
            });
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
            package: None,
        });
    }
}

/// The other running copies of the app on the same file. They tell each other
/// as they publish, and so none has to look.
struct Others {
    bell: Bell,
    jobs: mpsc::Sender<Job>,
    /// Told, and not looked at yet: many rings are one look.
    told: Arc<AtomicBool>,
    listening: bool,
}

impl Others {
    fn new(file: &Path, jobs: mpsc::Sender<Job>) -> Self {
        Self {
            bell: Bell::new(file.with_extension("bell")),
            jobs,
            told: Arc::default(),
            listening: false,
        }
    }

    /// Passes on what `engine` published, and listens once it has a follower
    /// or something is `shown`.
    fn meet(&mut self, engine: &mut Engine, shown: bool) {
        if engine.take_news() {
            self.bell.ring();
        }
        if self.listening || !(shown || engine.has_followers()) {
            return;
        }
        self.listening = true;
        let (jobs, told) = (self.jobs.clone(), Arc::clone(&self.told));
        self.bell.listen(move || {
            if !told.swap(true, Ordering::AcqRel) {
                let _ = jobs.send(Job::Others);
            }
        });
        // What came between its first look and this.
        engine.look_again();
    }
}

/// Sleeps until a message comes or an event is due again.
fn run(
    host: &Handle,
    mut engine: Engine,
    inbox: &mpsc::Receiver<Job>,
    file: PathBuf,
    mut others: Others,
    mut log: Option<Log>,
) {
    let look = |log: &Option<Log>, look| {
        if let Some(log) = log {
            log.look(look);
        }
    };
    loop {
        others.meet(&mut engine, log.is_some());
        let (news, next) = engine.due(now());
        if !news.is_empty() {
            look(&log, Look::News);
        }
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
                if from.is_empty() {
                    let page = message["gone"].as_str().map(str::to_owned);
                    // One of a package is a follower's: the page is the app's own.
                    let follower = message["package"].is_string();
                    if !follower && (page.is_some() || message["closed"] == true) {
                        look(&log, Look::Gone(origin, page));
                    }
                    // And one the app says of a page is no follower's.
                    if message["app"] == true {
                        continue;
                    }
                }
                if let Some(answer) =
                    engine.heard(&from, package.as_deref(), origin, &message, now())
                {
                    tell(host, answer);
                }
                look(&log, Look::News);
            },
            Ok(Job::Show(from, origin, mut message)) => {
                if message["show"] != false {
                    log = log.or_else(|| Log::start(host, file.clone(), Vec::new()));
                }
                look(&log, Look::Show(origin, from, message["show"].take()));
            },
            Ok(Job::Others) => {
                others.told.store(false, Ordering::Release);
                engine.look_again();
                look(&log, Look::News);
            },
            Err(RecvTimeoutError::Timeout) => {},
            Ok(Job::Quit) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let pages = log.map(Log::end).unwrap_or_default();
    let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
    left.retain(|(of, _)| *of != file);
    left.push((file, (engine.into_live(), pages)));
}

fn take(file: &Path) -> Left {
    let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
    let at = left.iter().position(|(of, _)| of == file);
    at.map(|at| left.swap_remove(at).1).unwrap_or_default()
}

fn tell(host: &Handle, out: Out) {
    let (origin, to) = (out.origin, out.to.clone());
    match from_json(&out.addressed()) {
        Ok(message) => host.send_to_origin(origin, &to, message),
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
