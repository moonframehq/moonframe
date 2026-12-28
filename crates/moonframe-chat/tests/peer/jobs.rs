//! A plugin's jobs with the real service: due while the app is closed, the
//! service killed, and a run nobody ended.
use super::*;

struct Plugin {
    jobs: Box<dyn Native>,
    host: Handle,
    seen: Arc<Mutex<Vec<Value>>>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Plugin {
    /// The app opened, with the plugin `brief` allowed jobs or not.
    fn open(folder: &Path, allowed: bool) -> Self {
        let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
        let events: moonframe_providers::Events = {
            let seen = Arc::clone(&seen);
            Arc::new(move |event| {
                if let Event::Sent { to, msg, .. } = event {
                    assert_eq!(to, "brief");
                    let mut msg = to_json(&msg);
                    // The app hands on a run, once it saw whose mod that is.
                    if msg["plugin"] == "brief" {
                        msg = msg["msg"].take();
                    }
                    seen.lock().unwrap().push(msg);
                }
            })
        };
        let settings = from_json(&json!({})).unwrap();
        let host = Handle::new("jobs", folder, settings, events);
        let mut jobs = moonframe_chat::jobs();
        jobs.start(&host).unwrap();
        let mut plugin = Self { jobs, host, seen };
        plugin.allow(allowed);
        plugin
    }

    /// The app quits: its window closes first.
    fn quit(mut self) {
        self.hears("", &json!({ "closed": true }));
    }

    fn allow(&mut self, allowed: bool) {
        let plugins: &[&str] = if allowed {
            &["brief"]
        } else {
            &[]
        };
        self.hears("", &json!({ "plugins": plugins }));
    }

    fn hears(&mut self, from: &str, message: &Value) {
        self.jobs
            .receive(&self.host, from, from_json(message).unwrap());
    }

    /// Asks as the plugin's mod, by way of the app; gives the answer.
    fn asks(&mut self, message: Value) -> Value {
        let by = json!({ "plugin": "brief", "mod": "brief" });
        self.hears("brief", &json!({ "by": by, "msg": message }));
        let mut seen = self.seen.lock().unwrap();
        let at = seen.iter().position(|msg| msg["job"].is_null()).unwrap();
        seen.remove(at)
    }

    /// Sleeps and ticks as the app does, until a run is told.
    fn run(&mut self) -> Value {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(told) = self.seen.lock().unwrap().pop() {
                return told["job"].clone();
            }
            assert!(Instant::now() < deadline, "no run came");
            assert!(self.jobs.needs_tick(), "nothing is to come");
            let wait = self.jobs.next_tick().unwrap();
            thread::sleep(wait.min(Duration::from_secs(1)));
            self.jobs.tick(&self.host);
        }
    }
}

/// Where the service is, in the app's own state folder.
fn service(folder: &Path) -> std::path::PathBuf {
    folder.join("moonframe/chat/default.schedules")
}

/// Ends the service at once, as a crash would.
fn kill(folder: &Path) {
    let dir = service(folder);
    let pid = moonframe_scheduler::pid(&dir).unwrap().unwrap();
    let killed = Program::new("kill").args(["-9", &pid.to_string()]).status();
    assert!(killed.unwrap().success());
    let deadline = Instant::now() + Duration::from_secs(10);
    while moonframe_scheduler::connect(&dir).is_ok() {
        assert!(Instant::now() < deadline, "the service goes on");
        thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn reach_a_plugin_across_launches(folder: &Path) {
    let mut plugin = Plugin::open(folder, true);
    let service = service(folder);
    assert!(!service.exists(), "the service started with no job");

    let at = now() + 3;
    let later = json!({ "schedule": "later", "at": at, "data": { "city": "Lyon" }, "id": 1 });
    let answer = plugin.asks(later.clone());
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!((&answer["id"], &answer["next"]), (&json!(1), &json!(at)));
    // Chats' schedules stay off: this enables nothing for them.
    assert!(!service.join("enabled").exists());

    // Closed as it comes due, and the service gone too.
    plugin.quit();
    kill(folder);
    thread::sleep(Duration::from_secs(4));
    let mut plugin = Plugin::open(folder, true);
    let run = plugin.run();
    assert_eq!(run["name"], "later");
    assert_eq!(run["due"], at);
    assert_eq!(run["attempt"], 1);
    assert_eq!(run["data"]["city"], "Lyon");

    // Not ended as the app quits: the same run comes again at the next launch.
    plugin.quit();
    let mut plugin = Plugin::open(folder, true);
    let again = plugin.run();
    assert_eq!(again["run"], run["run"]);
    assert_eq!(again["attempt"], 2);

    // The service killed as the plugin works: the end is told to a new one.
    kill(folder);
    let done = plugin.asks(json!({ "done": again["run"] }));
    assert_eq!(done, json!({ "jobs": "done", "ok": true }));
    assert!(plugin.seen.lock().unwrap().is_empty());

    // Taken back by the user, nothing is told, nor taken.
    let soon = json!({ "schedule": "soon", "at": now() + 2 });
    assert_eq!(plugin.asks(soon.clone())["ok"], true);
    plugin.allow(false);
    assert!(!plugin.jobs.needs_tick());
    thread::sleep(Duration::from_secs(3));
    plugin.jobs.tick(&plugin.host);
    assert_eq!(plugin.asks(soon)["ok"], false);
    assert!(plugin.seen.lock().unwrap().is_empty());
    kill(folder);
}
