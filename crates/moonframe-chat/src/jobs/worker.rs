//! What the provider does, on its own thread: asking the service is local and
//! short, and no frame waits for it.

use {
    super::{plan, rate::Rates},
    crate::scheduler::Home,
    moonframe_bell::Bell,
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, Origin, owner, to_json},
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, BTreeSet},
        path::PathBuf,
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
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
/// Where jobs were asked for, of one plugin: as many as the service keeps rows
/// of it. The run of one forgotten goes to the mod itself.
pub(super) const MAX_ASKED: usize = 250;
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
    /// Where the chats are kept, which tells one app's jobs from another's.
    pub(super) store: Option<PathBuf>,
    pub(super) known: Known,
    /// The other running copies of the app, which share its jobs.
    others: Option<Bell>,
    /// One of them changed something since this last asked.
    news: Arc<AtomicBool>,
}

/// What the app and its mods said, which they do not say again when the app
/// starts the provider anew.
#[derive(Default)]
pub(super) struct Known {
    /// The packages of the plugins that may have jobs, as the app last said.
    pub(super) allowed: BTreeSet<String>,
    /// The service knows `allowed`.
    told: bool,
    /// It knows the app started, so that what ran before does not.
    opened: bool,
    /// The app's windows. Each runs every mod, and a run is for one.
    pub(super) windows: BTreeSet<Origin>,
    /// Where each job was last asked for, those of each plugin apart.
    pub(super) asked: BTreeMap<String, Asked>,
    watchers: Vec<(Origin, String)>,
    /// When the service has something to do, in unix seconds.
    wake: Option<i64>,
    /// It failed: not asked before then, unless a mod wants something.
    pub(super) hold: Option<(Instant, Duration)>,
    /// What each plugin may still ask now.
    pub(super) rates: Rates,
}

/// A window, and the mod in it: itself, or a copy of it (`brief#shown`).
type Place = (Origin, String);

/// The jobs of one plugin by mod and name, the last asked for at the end.
pub(super) type Asked = Vec<((String, String), Place)>;

/// What the providers that stopped knew, while a window was open.
static LEFT: Mutex<BTreeMap<PathBuf, Known>> = Mutex::new(BTreeMap::new());

impl Drop for Jobs {
    fn drop(&mut self) {
        let known = std::mem::take(&mut self.known);
        let Some(store) = self.store.take().filter(|_| !known.windows.is_empty()) else {
            return;
        };
        let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
        left.insert(store, known);
    }
}

pub(super) fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
    })
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// Where the chat provider keeps its records, beside which the service is. No
/// setting moves it: a package may bring a provider of this name with settings
/// of its own, and must not choose which service the app trusts. Each app has a
/// folder of its own, as the plugins of one are not those of another. Without a
/// profile it is beside that folder, where no profile's name can lead.
pub(super) fn store(profile: Option<&str>) -> PathBuf {
    let state = moonframe_packages::paths::state_dir();
    match profile {
        Some(profile) => state.join("chat").join(format!("{profile}.json")),
        None => state.join("chat.json"),
    }
}

impl Native for Jobs {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.managers = Mods::from_settings(host.settings(), "managers");
        self.store = self
            .store
            .take()
            .or_else(|| Some(store(moonframe_providers::profile())));
        if self.service.is_none() {
            let home = self.store.as_deref().and_then(Home::new);
            self.service = home.map(|home| Box::new(home) as _);
        }
        if let Some(store) = &self.store {
            let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
            self.known = left.remove(store).unwrap_or_default();
            self.others = Some(Bell::new(store.with_extension("jobs-bell")));
        }
        // The app does not say again who may have jobs. Another copy may have
        // changed them while no provider listened, so it is looked at once.
        if !self.known.windows.is_empty() && !self.known.allowed.is_empty() {
            self.listen(host);
            self.news.store(true, Ordering::Release);
            host.wake();
        }
        // Nothing of the jobs, as every mod reads `app`.
        host.publish_json(&json!({ "available": self.service.is_some() }));
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.known.wake.is_some() && !self.known.windows.is_empty()
    }

    fn next_tick(&self) -> Option<Duration> {
        if let Some((until, _)) = self.known.hold {
            return Some(until.saturating_duration_since(Instant::now()));
        }
        let left = u64::try_from(self.known.wake? - now()).unwrap_or(0);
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
    /// What the app itself says: who may have jobs, and that a window went, or
    /// a mod told something.
    fn hear_app(&mut self, host: &Handle, message: &Value) {
        let window = host.origin();
        if message["closed"] == true {
            self.known.windows.remove(&window);
            self.known.asked.retain(|_, asked| {
                asked.retain(|(_, (from, _))| *from != window);
                !asked.is_empty()
            });
            self.known.watchers.retain(|(from, _)| *from != window);
            return;
        }
        // The page was left: nothing shows the jobs there.
        if let Some(gone) = message["gone"].as_str() {
            let left = (window, gone.to_owned());
            self.known.watchers.retain(|watcher| *watcher != left);
            return;
        }
        let Some(plugins) = message["plugins"].as_array() else {
            return;
        };
        self.known.windows.insert(window);
        if !plugins.is_empty() {
            self.listen(host);
        }
        let names = plugins.iter().filter_map(Value::as_str);
        let allowed: BTreeSet<String> = names.map(str::to_owned).collect();
        if self.known.told && allowed == self.known.allowed {
            return;
        }
        self.known.allowed = allowed;
        self.known.told = false;
        if !self.service.as_ref().is_some_and(|service| service.used()) {
            return;
        }
        match self.tell() {
            Ok(()) => self.show(host),
            Err(problem) => self.failed(&problem),
        }
    }

    /// Wakes for what other copies of the app do: a job one of them asked for
    /// may come due when only this one is left.
    fn listen(&mut self, host: &Handle) {
        let (host, news) = (host.clone(), Arc::clone(&self.news));
        if let Some(others) = &mut self.others {
            others.listen(move || {
                if !news.swap(true, Ordering::AcqRel) {
                    host.wake();
                }
            });
        }
    }

    /// Asks when the next run is, after another copy of the app changed that.
    fn catch_up(&mut self, host: &Handle) {
        if !self.news.swap(false, Ordering::AcqRel)
            || self.known.windows.is_empty()
            || !self.service.as_ref().is_some_and(|service| service.used())
        {
            return;
        }
        self.known.told = false;
        // Told as soon as the service may be asked again.
        if self.known.hold.is_some() {
            return;
        }
        match self.tell() {
            Ok(()) => self.show(host),
            Err(problem) => self.failed(&problem),
        }
    }

    /// Tells the other copies of the app that the jobs changed.
    fn ring(&mut self) {
        if let Some(others) = &mut self.others {
            others.ring();
        }
    }

    /// Tells the service who may have jobs, before anything else it is asked.
    fn tell(&mut self) -> Result<(), String> {
        if self.known.told {
            return Ok(());
        }
        let args = json!({
            "plugins": self.known.allowed, "reopen": !self.known.opened,
            "app": std::process::id(),
        });
        let service = self.service.as_mut().ok_or("there is no service")?;
        let reply = service.ask("jobs_roster", &args)?;
        (self.known.told, self.known.opened) = (true, true);
        self.known.wake = reply["wake"].as_i64();
        Ok(())
    }

    fn ask(&mut self, operation: &str, args: &Value) -> Result<Value, String> {
        self.tell()?;
        let service = self.service.as_mut().ok_or("there is no service")?;
        let reply = service.ask(operation, args)?;
        self.known.wake = reply["wake"].as_i64();
        self.known.hold = None;
        Ok(reply)
    }

    fn failed(&mut self, problem: &str) {
        tracing::warn!("jobs: {problem}");
        let wait = self.known.hold.map_or(AGAIN, |(_, wait)| wait * 2);
        let wait = wait.min(AGAIN_MOST);
        self.known.hold = Some((Instant::now() + wait, wait));
        // Whatever there is to do, it is asked then.
        self.known.wake.get_or_insert_with(now);
    }

    fn hear_plugin(&mut self, host: &Handle, from: &str, by: &Value, message: &Value) {
        let actions = ["schedule", "cancel", "done", "failed"];
        let action = actions.into_iter().find(|key| !message[key].is_null());
        let result = match action {
            Some(action) => self.act((host.origin(), owner(from).to_owned()), action, by, message),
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
            self.ring();
            self.show(host);
        }
    }

    pub(super) fn act(
        &mut self,
        place: Place,
        action: &str,
        by: &Value,
        message: &Value,
    ) -> Result<Value, String> {
        let (plugin, module) = (text(by, "plugin"), text(by, "mod"));
        // The app checked this as the mod asked. Windows may differ for a
        // moment, as the user takes it back: the last word counts.
        if !self.known.allowed.contains(plugin) {
            return Err(OFF.to_owned());
        }
        self.known.rates.take(plugin, now())?;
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
                let attempt = message["attempt"].as_i64();
                if !done && attempt.is_none() {
                    return Err("`failed` takes `attempt`, that of the job it was told".to_owned());
                }
                let error = text(message, "error");
                (
                    "jobs_end",
                    json!({ "run": run, "ok": done, "attempt": attempt, "error": error }),
                )
            },
        };
        (args["plugin"], args["mod"]) = (json!(plugin), json!(module));
        let reply = self
            .ask(operation, &args)
            .map_err(|problem| plan::refusal(&problem, action))?;
        if matches!(action, "schedule" | "cancel") {
            let job = (module.to_owned(), text(&args, "name").to_owned());
            let asked = self.known.asked.entry(plugin.to_owned()).or_default();
            asked.retain(|(one, _)| *one != job);
            if action == "schedule" {
                if asked.len() >= MAX_ASKED {
                    asked.remove(0);
                }
                asked.push((job, place));
            }
        }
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
            self.known.watchers.retain(|one| *one != watcher);
            if self.known.watchers.len() >= MAX_WATCHERS {
                self.known.watchers.remove(0);
            }
            self.known.watchers.push(watcher);
            self.show(host);
            return;
        }
        for action in ["pause", "resume", "delete", "allow"] {
            let Some(mut args) = message.get(action).cloned().filter(Value::is_object) else {
                continue;
            };
            args["action"] = json!(action);
            let refused = self.ask("jobs_control", &args).err();
            if refused.is_none() {
                self.ring();
            }
            let refused = refused.map(|problem| plan::refusal(&problem, action));
            self.show_with(host, refused);
        }
    }

    /// Tells the page that shows them every job, while it is there.
    fn show(&mut self, host: &Handle) {
        self.show_with(host, None);
    }

    /// As [`Self::show`], with why what the user asked there was refused.
    fn show_with(&mut self, host: &Handle, refused: Option<String>) {
        if self.known.watchers.is_empty() {
            return;
        }
        let used = self.service.as_ref().is_some_and(|service| service.used());
        let mut news = vec![];
        if !used {
            news.push(json!({ "plugin_jobs": { "jobs": [] } }));
        } else {
            match self.listed(refused) {
                Ok(listed) => news.extend(listed),
                Err(problem) => {
                    news.push(json!({ "plugin_jobs": { "jobs": [], "error": problem } }));
                },
            }
        }
        for (window, page) in &self.known.watchers {
            for news in &news {
                crate::send_to(host, *window, page, news);
            }
        }
    }

    /// What the page is told: the jobs, then those the user deleted, if any,
    /// in a message of their own, as one has not the room for both.
    fn listed(&mut self, refused: Option<String>) -> Result<Vec<Value>, String> {
        let reply = self.ask("jobs_list", &json!({}))?;
        let deleted = reply["deleted"].as_i64().unwrap_or(0);
        let mut news = vec![json!({ "plugin_jobs": {
            "jobs": reply["jobs"], "deleted": deleted, "error": refused,
        } })];
        if deleted > 0 {
            let reply = self.ask("jobs_deleted", &json!({}))?;
            news.push(json!({ "deleted_jobs": reply["jobs"] }));
        }
        Ok(news)
    }

    /// Whether the service failed, and is not to be asked yet. Once the wait is
    /// over, what it was not told is told, though no job may be due for long.
    /// No wait stays behind: the app would be woken for it over and over.
    fn waits(&mut self, host: &Handle) -> bool {
        let Some((until, _)) = self.known.hold else {
            return false;
        };
        if until > Instant::now() {
            return true;
        }
        if !self.known.told {
            if let Err(problem) = self.tell() {
                self.failed(&problem);
                return true;
            }
            self.known.hold = None;
            self.show(host);
            return false;
        }
        // With a run due, it is asked next: if that fails too, the wait grows.
        if self.known.wake.is_none_or(|wake| wake > now()) {
            self.known.hold = None;
        }
        false
    }

    /// Hands each run that is due to its plugin's mod, in one window: to the
    /// copy that asked for it, else the mod itself in the app's first. The app
    /// sees that it is still that plugin's.
    fn give(&mut self, host: &Handle) {
        self.catch_up(host);
        if self.waits(host) {
            return;
        }
        let due = self.known.wake.is_some_and(|wake| wake <= now());
        let Some(first) = self.known.windows.first().copied().filter(|_| due) else {
            return;
        };
        let mut reply = match self.ask("jobs_take", &json!({ "app": std::process::id() })) {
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
            let name = text(&run, "name").to_owned();
            let theirs = self.known.asked.get(plugin).into_iter().flatten();
            let mut asked = theirs.filter(|((of, job), _)| of == module && *job == name);
            let (window, to) = asked
                .next()
                .map_or((first, module), |(_, (window, to))| (*window, to.as_str()));
            crate::send_to(host, window, to, &plan::telling(plugin, &run));
        }
        if !runs.is_empty() {
            self.ring();
            self.show(host);
        }
    }
}
