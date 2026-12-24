//! The provider: passes what mods ask to the thread that keeps the feeds.

use {
    crate::{
        fetch::Fetcher,
        store::Store,
        worker::{Asker, Job, Worker, answer},
    },
    moonframe_core::Data,
    moonframe_providers::{Components, Handle, Mods, Native, owner, to_json},
    serde_json::json,
    std::{path::PathBuf, sync::mpsc, thread},
};

/// Minutes between two asks of a feed, unless `[settings] minutes` says.
const MINUTES: i64 = 30;
/// The fewest: feeds are other people's servers.
const FEWEST: i64 = 5;

pub fn native() -> Box<dyn Native> {
    Box::new(Feeds::new(file(), Fetcher::new()))
}

struct Feeds {
    file: PathBuf,
    fetcher: Fetcher,
    writers: Mods,
    components: Components,
    jobs: Option<mpsc::Sender<Job>>,
    problem: Option<String>,
}

impl Feeds {
    fn new(file: PathBuf, fetcher: Fetcher) -> Self {
        Self {
            file,
            fetcher,
            writers: Mods::default(),
            components: Components::default(),
            jobs: None,
            problem: None,
        }
    }

    fn serve(&mut self, host: &Handle) -> Result<(), String> {
        let store = Store::open(&self.file)?;
        let minutes = to_json(host.settings())["minutes"]
            .as_f64()
            .map_or(MINUTES, |minutes| minutes as i64);
        let every = minutes.clamp(FEWEST, 24 * 60) * 60;
        let (jobs, inbox) = mpsc::channel();
        let worker = Worker::new(
            host.clone(),
            store,
            self.fetcher.clone(),
            every,
            jobs.clone(),
        );
        thread::Builder::new()
            .name("feeds".to_owned())
            .spawn(move || worker.run(&inbox))
            .map_err(|error| format!("cannot keep the feeds: {error}"))?;
        self.jobs = Some(jobs);
        Ok(())
    }
}

impl Drop for Feeds {
    fn drop(&mut self) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::Quit);
        }
    }
}

impl Native for Feeds {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.writers = Mods::from_settings(host.settings(), "writers");
        self.components = Components::from_settings(host.settings(), "components");
        if let Err(problem) = self.serve(host) {
            host.publish_json(&json!({
                "available": false, "error": problem, "refreshing": false,
                "unread": 0, "feeds": [], "entries": [],
            }));
            self.problem = Some(problem);
        }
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
        let message = to_json(&message);
        let asker = Asker {
            from: from.to_owned(),
            origin: host.origin(),
        };
        let refused = if !self.writers.allows(from) && !self.components.allows(from) {
            let owner = owner(from);
            format!("`{owner}` may not use the feeds: add it to `writers` in providers/feeds")
        } else if let Some(problem) = &self.problem {
            problem.clone()
        } else {
            if let Some(jobs) = &self.jobs {
                let _ = jobs.send(Job::Heard(asker, message));
            }
            return;
        };
        let reply = json!({ "reply": message.get("id") });
        answer(host, &asker, reply, Err(refused));
    }
}

/// Each app has a state folder of its own, and each of its profiles a file.
fn file() -> PathBuf {
    moonframe_packages::paths::state_dir().join(match moonframe_providers::profile() {
        Some(profile) => format!("feeds-{profile}.sqlite"),
        None => "feeds.sqlite".to_owned(),
    })
}

#[cfg(test)]
#[path = "provider/tests.rs"]
mod tests;
