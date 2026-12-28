//! What the provider does, on its own thread: asking the service is local and
//! short, and no frame waits for it.

use {
    super::plan,
    crate::scheduler::Home,
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, Origin, owner, to_json},
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, BTreeSet},
        path::PathBuf,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
};

/// The longest sleep while a job is to come: it stands still while the
/// machine sleeps, and this notices. Nothing is asked until the job is due.
const LONGEST: Duration = Duration::from_secs(300);
/// How long after the service failed it is asked again, twice as long each
/// time.
const AGAIN: Duration = Duration::from_secs(5);
const AGAIN_MOST: Duration = Duration::from_secs(600);
/// Managers' views told of changes.
const MAX_WATCHERS: usize = 16;
const OFF: &str = "the user did not allow this plugin jobs, or turned it off";

/// How the service is asked, which a test stands in for.
pub(super) trait Service: Send {
    /// Whether any plugin ever had a job: if none did, there is nothing to ask.
    fn used(&self) -> bool;
    fn ask(&mut self, operation: &str, args: &Value) -> Result<Value, String>;
}

impl Service for Home {
    fn used(&self) -> bool {
        self.has_jobs()
    }

    fn ask(&mut self, operation: &str, args: &Value) -> Result<Value, String> {
        self.jobs(operation, args)
            .map_err(|problem| problem.to_string())
    }
}

#[derive(Default)]
pub(super) struct Jobs {
    pub(super) service: Option<Box<dyn Service>>,
    managers: Mods,
    /// The plugins that may have jobs, as the app last said.
    allowed: BTreeSet<String>,
    /// The service knows [`Self::allowed`].
    told: bool,
    /// It knows the app started, so that what ran before does not.
    opened: bool,
    /// The app's windows. Each runs every mod, and a run is for one.
    pub(super) windows: BTreeSet<Origin>,
    /// Where each mod, by its plugin, last asked something from.
    pub(super) asked: BTreeMap<(String, String), Origin>,
    watchers: Vec<(Origin, String)>,
    /// When the service has something to do, in unix seconds.
    wake: Option<i64>,
    /// It failed: not asked before then, unless a mod wants something.
    hold: Option<(Instant, Duration)>,
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
    })
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// Where the chat provider keeps its records, beside which the service is.
fn store(settings: &Value) -> Option<PathBuf> {
    if let Some(store) = settings["store"].as_str() {
        return Some(PathBuf::from(store));
    }
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(moonframe_providers::program::home()?.join(".local/state")))?;
    let profile = moonframe_providers::profile().unwrap_or("default");
    Some(state.join("moonframe/chat").join(format!("{profile}.json")))
}

impl Native for Jobs {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let settings = to_json(host.settings());
        self.managers = Mods::from_settings(host.settings(), "managers");
        if self.service.is_none() {
            let home = store(&settings).and_then(|store| Home::new(&store));
            self.service = home.map(|home| Box::new(home) as _);
        }
        // Nothing of the jobs, as every mod reads `app`.
        host.publish_json(&json!({ "available": self.service.is_some() }));
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.wake.is_some() && !self.windows.is_empty()
    }

    fn next_tick(&self) -> Option<Duration> {
        if let Some((until, _)) = self.hold {
            return Some(until.saturating_duration_since(Instant::now()));
        }
        let left = u64::try_from(self.wake? - now()).unwrap_or(0);
        Some(Duration::from_secs(left).min(LONGEST))
    }

    fn tick(&mut self, host: &Handle) {
        self.give(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        if from.is_empty() {
            self.hear_app(host, &message);
        } else if message["by"].is_object() {
            self.hear_plugin(host, from, &message["by"], &message["msg"]);
        } else if message["app"] == true {
            self.hear_manager(host, from, &message["msg"]);
        }
        self.give(host);
    }
}

impl Jobs {
    /// What the app itself says: who may have jobs, and that a window went.
    fn hear_app(&mut self, host: &Handle, message: &Value) {
        let window = host.origin();
        if message["closed"] == true {
            self.windows.remove(&window);
            self.asked.retain(|_, from| *from != window);
            self.watchers.retain(|(from, _)| *from != window);
            return;
        }
        let Some(plugins) = message["plugins"].as_array() else {
            return;
        };
        self.windows.insert(window);
        let names = plugins.iter().filter_map(Value::as_str);
        let allowed: BTreeSet<String> = names.map(str::to_owned).collect();
        if self.told && allowed == self.allowed {
            return;
        }
        self.allowed = allowed;
        self.told = false;
        if !self.service.as_ref().is_some_and(|service| service.used()) {
            return;
        }
        match self.tell() {
            Ok(()) => self.show(host),
            Err(problem) => self.failed(&problem),
        }
    }

    /// Tells the service who may have jobs, before anything else it is asked.
    fn tell(&mut self) -> Result<(), String> {
        if self.told {
            return Ok(());
        }
        let args = json!({ "plugins": self.allowed, "reopen": !self.opened });
        let service = self.service.as_mut().ok_or("there is no service")?;
        let reply = service.ask("jobs_roster", &args)?;
        (self.told, self.opened) = (true, true);
        self.wake = reply["wake"].as_i64();
        Ok(())
    }

    fn ask(&mut self, operation: &str, args: &Value) -> Result<Value, String> {
        self.tell()?;
        let service = self.service.as_mut().ok_or("there is no service")?;
        let reply = service.ask(operation, args)?;
        self.wake = reply["wake"].as_i64();
        self.hold = None;
        Ok(reply)
    }

    fn failed(&mut self, problem: &str) {
        tracing::warn!("jobs: {problem}");
        let wait = self.hold.map_or(AGAIN, |(_, wait)| wait * 2);
        let wait = wait.min(AGAIN_MOST);
        self.hold = Some((Instant::now() + wait, wait));
        // Whatever there is to do, it is asked then.
        self.wake.get_or_insert_with(now);
    }

    fn hear_plugin(&mut self, host: &Handle, from: &str, by: &Value, message: &Value) {
        let actions = ["schedule", "cancel", "done", "failed"];
        let action = actions.into_iter().find(|key| !message[key].is_null());
        let result = match action {
            Some(action) => self.act(host.origin(), action, by, message),
            None => Err(format!("a message has one of {}", actions.join(", "))),
        };
        let mut answer = match result {
            Ok(answer) => answer,
            Err(error) => json!({ "ok": false, "error": error }),
        };
        answer["jobs"] = json!(action.unwrap_or("refused"));
        if !message["id"].is_null() {
            answer["id"] = message["id"].clone();
        }
        crate::send(host, from, &answer);
        if answer["ok"] == true {
            self.show(host);
        }
    }

    fn act(
        &mut self,
        window: Origin,
        action: &str,
        by: &Value,
        message: &Value,
    ) -> Result<Value, String> {
        let (plugin, module) = (text(by, "plugin"), text(by, "mod"));
        // The app checked this as the mod asked. Windows may differ for a
        // moment, as the user takes it back: the last word counts.
        if !self.allowed.contains(plugin) {
            return Err(OFF.to_owned());
        }
        let owner = (plugin.to_owned(), module.to_owned());
        self.asked.insert(owner, window);
        // Nobody had a job yet: the service is not started to hear so.
        let used = self.service.as_ref().is_some_and(|service| service.used());
        if action == "cancel" && !used {
            return Ok(json!({ "ok": true }));
        }
        let (operation, mut args) = match action {
            "schedule" => {
                let zone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_owned());
                ("jobs_schedule", plan::read(message, &zone)?)
            },
            "cancel" => (
                "jobs_cancel",
                json!({ "name": plan::name(&message["cancel"])? }),
            ),
            _ => {
                let run = text(message, action);
                let done = action == "done";
                (
                    "jobs_end",
                    json!({ "run": run, "ok": done, "error": text(message, "error") }),
                )
            },
        };
        (args["plugin"], args["mod"]) = (json!(plugin), json!(module));
        let reply = self
            .ask(operation, &args)
            .map_err(|problem| plan::refusal(&problem, action))?;
        let mut answer = json!({ "ok": true });
        if action == "schedule" {
            answer["name"] = args["name"].take();
            answer["paused"] = reply["paused"].clone();
            if !reply["next"].is_null() {
                answer["next"] = reply["next"].clone();
            }
        }
        Ok(answer)
    }

    fn hear_manager(&mut self, host: &Handle, from: &str, message: &Value) {
        // The app says every mod on the way to it is its own, so an instance
        // of the page (`schedules#shown`) is the page.
        let top = owner(from).split('#').next().unwrap_or_default();
        if !self.managers.allows(top) {
            tracing::warn!("jobs: `{from}` is not one of `managers`");
            return;
        }
        if message["show"] == true {
            let watcher = (host.origin(), from.to_owned());
            self.watchers.retain(|one| *one != watcher);
            if self.watchers.len() >= MAX_WATCHERS {
                self.watchers.remove(0);
            }
            self.watchers.push(watcher);
            self.show(host);
            return;
        }
        for action in ["pause", "resume", "delete"] {
            let Some(mut args) = message.get(action).cloned().filter(Value::is_object) else {
                continue;
            };
            args["action"] = json!(action);
            if let Err(problem) = self.ask("jobs_control", &args) {
                tracing::warn!("jobs: cannot {action}: {problem}");
            }
            self.show(host);
        }
    }

    /// Tells the page that shows them every job, while it is there.
    fn show(&mut self, host: &Handle) {
        if self.watchers.is_empty() {
            return;
        }
        let used = self.service.as_ref().is_some_and(|service| service.used());
        let shown = if !used {
            json!({ "jobs": [] })
        } else {
            match self.ask("jobs_list", &json!({})) {
                Ok(reply) => json!({ "jobs": reply["jobs"] }),
                Err(problem) => json!({ "jobs": [], "error": problem }),
            }
        };
        let news = json!({ "plugin_jobs": shown });
        for (window, page) in &self.watchers {
            crate::send_to(host, *window, page, &news);
        }
    }

    /// Hands each run that is due to its plugin's mod, in one window: where it
    /// last asked for something, else the app's first.
    fn give(&mut self, host: &Handle) {
        if (self.hold).is_some_and(|(until, _)| until > Instant::now()) {
            return;
        }
        let due = self.wake.is_some_and(|wake| wake <= now());
        let Some(first) = self.windows.first().copied().filter(|_| due) else {
            return;
        };
        let mut reply = match self.ask("jobs_take", &json!({})) {
            Ok(reply) => reply,
            Err(problem) => {
                self.failed(&problem);
                return;
            },
        };
        let runs = match reply["runs"].take() {
            Value::Array(runs) => runs,
            _ => return,
        };
        for mut run in runs.iter().cloned() {
            let (plugin, module) = (run["plugin"].take(), run["mod"].take());
            let (Some(plugin), Some(module)) = (plugin.as_str(), module.as_str()) else {
                continue;
            };
            if let Some(run) = run.as_object_mut() {
                run.retain(|_, value| !value.is_null());
            }
            let asked = self.asked.get(&(plugin.to_owned(), module.to_owned()));
            let window = asked.copied().unwrap_or(first);
            crate::send_to(host, window, module, &json!({ "job": run }));
        }
        if !runs.is_empty() {
            self.show(host);
        }
    }
}
