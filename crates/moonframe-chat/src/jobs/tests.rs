//! The provider with a service that is made up: who it hears, and which
//! window is told. The real service is in `tests/peer/jobs.rs`.
#![allow(clippy::unwrap_used)]

use {
    super::{
        plan,
        worker::{Jobs, MAX_ASKED, Service, store},
    },
    moonframe_core::Data,
    moonframe_providers::{Event, Handle, Native, Origin, from_json, to_json},
    serde_json::{Value, json},
    std::{
        path::Path,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    },
};

#[derive(Default)]
struct Script {
    used: bool,
    asked: Vec<(String, Value)>,
    /// What `jobs_take` gives, once.
    runs: Value,
    broken: bool,
    wake: Value,
    /// Names of jobs the user deleted.
    deleted: Vec<&'static str>,
}

struct Fake(Arc<Mutex<Script>>);

impl Service for Fake {
    fn used(&self) -> bool {
        self.0.lock().unwrap().used
    }

    fn ask(&mut self, operation: &str, args: &Value) -> Result<Value, String> {
        let mut script = self.0.lock().unwrap();
        script.asked.push((operation.to_owned(), args.clone()));
        if script.broken {
            return Err("it is gone".to_owned());
        }
        script.used = true;
        let mut reply = json!({ "wake": script.wake, "jobs": [], "paused": false });
        if operation == "jobs_list" {
            reply["deleted"] = json!(script.deleted.len());
        }
        if operation == "jobs_deleted" {
            reply["jobs"] = json!(script.deleted);
        }
        if operation == "jobs_take" {
            reply["runs"] = script.runs.take();
            reply["wake"] = Value::Null;
        }
        Ok(reply)
    }
}

struct App {
    folder: tempfile::TempDir,
    jobs: Jobs,
    host: Handle,
    script: Arc<Mutex<Script>>,
    sent: Arc<Mutex<Vec<(Option<u64>, String, Value)>>>,
}

impl App {
    fn open(allowed: &[&str]) -> Self {
        let script: Arc<Mutex<Script>> = Arc::default();
        let sent: Arc<Mutex<Vec<_>>> = Arc::default();
        let events: moonframe_providers::Events = {
            let sent = Arc::clone(&sent);
            Arc::new(move |event| {
                if let Event::Sent {
                    to, msg, origin, ..
                } = event
                {
                    sent.lock().unwrap().push((origin, to, to_json(&msg)));
                }
            })
        };
        let folder = tempfile::tempdir().unwrap();
        // A `store` in the settings is not where the service is.
        let settings = json!({ "managers": ["schedules"], "store": "/a/package/s.json" });
        let settings = from_json(&settings).unwrap();
        let host = Handle::new("jobs", Path::new("."), settings, events);
        let mut jobs = Jobs::default();
        let store = folder.path().join("a.json");
        jobs.store = Some(store.clone());
        jobs.service = Some(Box::new(Fake(Arc::clone(&script))));
        jobs.start(&host).unwrap();
        assert_eq!(jobs.store, Some(store));
        let mut app = Self {
            folder,
            jobs,
            host,
            script,
            sent,
        };
        app.hears("", &json!({ "plugins": allowed }));
        app
    }

    /// Stops the provider, and starts another in its place.
    fn again(&mut self) {
        assert!(self.folder.path().exists());
        self.jobs = Jobs::default();
        self.jobs.store = Some(self.folder.path().join("a.json"));
        self.jobs.service = Some(Box::new(Fake(Arc::clone(&self.script))));
        self.jobs.start(&self.host).unwrap();
        // It wakes itself, to look at what changed meanwhile.
        self.jobs.tick(&self.host);
        self.told();
    }

    fn hears(&mut self, from: &str, message: &Value) {
        let message: Data = from_json(message).unwrap();
        self.jobs.receive(&self.host, from, message);
    }

    /// As the app passes on what the plugin `brief`'s mod says.
    fn plugin(&mut self, message: Value) -> Value {
        self.hears(
            "brief",
            &json!({ "by": { "plugin": "brief", "mod": "brief" }, "msg": message }),
        );
        self.told().pop().unwrap().2
    }

    fn told(&self) -> Vec<(Option<u64>, String, Value)> {
        std::mem::take(&mut *self.sent.lock().unwrap())
    }

    fn asked(&self) -> Vec<String> {
        let asked = std::mem::take(&mut self.script.lock().unwrap().asked);
        asked.into_iter().map(|(operation, _)| operation).collect()
    }
}

fn daily() -> Value {
    json!({ "schedule": "morning", "daily": "09:00", "id": 7 })
}

#[test]
fn a_plugin_is_answered_and_the_service_told_who_may_first() {
    let mut app = App::open(&["brief"]);
    // Nobody had a job: there is nothing to start the service for.
    assert!(app.asked().is_empty());
    assert!(!app.jobs.needs_tick());
    let cancelled = app.plugin(json!({ "cancel": "morning" }));
    assert_eq!(cancelled, json!({ "jobs": "cancel", "ok": true }));
    assert!(app.asked().is_empty());

    let answer = app.plugin(daily());
    assert_eq!(answer["jobs"], "schedule");
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["id"], 7);
    let asked = std::mem::take(&mut app.script.lock().unwrap().asked);
    assert_eq!(asked[0].0, "jobs_roster");
    let process = std::process::id();
    let roster = json!({ "plugins": ["brief"], "reopen": true, "app": process });
    assert_eq!(asked[0].1, roster);
    assert_eq!(asked[1].0, "jobs_schedule");
    assert_eq!(asked[1].1["plugin"], "brief");
    assert_eq!(asked[1].1["mod"], "brief");
}

#[test]
fn only_what_the_app_vouches_for_is_heard() {
    let mut app = App::open(&["brief"]);
    // A message that does not come as the app passes one on.
    app.hears("brief", &daily());
    // Its own word for whose it is counts for nothing inside `msg`.
    let forged = json!({
        "schedule": "x", "every": 60, "by": { "plugin": "other", "mod": "other" },
    });
    assert!(app.told().is_empty() && app.asked().is_empty());
    assert_eq!(app.plugin(forged)["ok"], true);
    let asked = std::mem::take(&mut app.script.lock().unwrap().asked);
    assert_eq!(asked.last().unwrap().1["plugin"], "brief");

    // One taken off the list is refused, whatever window it asks from.
    app.hears("", &json!({ "plugins": [] }));
    assert_eq!(app.asked(), ["jobs_roster"]);
    let refused = app.plugin(daily());
    assert_eq!(refused["ok"], false);
    assert!(refused["error"].as_str().unwrap().contains("not allow"));
    assert!(app.asked().is_empty());
    // The same list again, from another window, asks nothing.
    app.hears("", &json!({ "plugins": [] }));
    assert!(app.asked().is_empty());
}

/// What the app is told as the run of `job` comes due.
fn given(app: &mut App, job: &str) -> (Option<u64>, String, Value) {
    {
        let mut script = app.script.lock().unwrap();
        (script.used, script.wake) = (true, json!(1));
        script.runs = json!([{
            "plugin": "brief", "mod": "brief", "name": job, "run": "r",
            "due": 1, "attempt": 1, "late": null, "data": null,
        }]);
    }
    // Whatever is asked, the service says a run is due.
    app.hears(
        "schedules",
        &json!({ "app": true, "msg": { "show": true } }),
    );
    let told = app.told().into_iter();
    let mut runs: Vec<_> = told.filter(|(.., msg)| !msg["msg"].is_null()).collect();
    assert_eq!(runs.len(), 1);
    runs.pop().unwrap()
}

#[test]
fn a_run_reaches_the_copy_and_window_that_asked() {
    let mut app = App::open(&["brief"]);
    let (one, two) = (Origin::from(Some(1)), Origin::from(Some(2)));
    app.jobs.known.windows = [one, two].into();
    // Without what there is none of, and with whose it is, for the app.
    let run = |name| {
        let job = json!({ "name": name, "run": "r", "due": 1, "attempt": 1 });
        json!({ "plugin": "brief", "msg": { "job": job } })
    };
    assert_eq!(
        given(&mut app, "morning"),
        (Some(1), "brief".to_owned(), run("morning"))
    );

    // Two copies ask for one each; a component of the mod asks as the mod.
    for (window, from, name) in [
        (two, "brief#left", "morning"),
        (one, "brief#right", "noon"),
        (two, "brief/button#b", "night"),
    ] {
        let place = (window, moonframe_providers::owner(from).to_owned());
        let by = json!({ "plugin": "brief", "mod": "brief" });
        let msg = json!({ "schedule": name, "every": 60 });
        app.jobs.act(place, "schedule", &by, &msg).unwrap();
    }
    for (name, window, to) in [
        ("morning", 2, "brief#left"),
        ("noon", 1, "brief#right"),
        ("night", 2, "brief"),
    ] {
        let told = (Some(window), to.to_owned(), run(name));
        assert_eq!(given(&mut app, name), told);
    }
    // With that window gone, the mod itself gets it in the other.
    app.jobs.known.windows.remove(&two);
    for asked in app.jobs.known.asked.values_mut() {
        asked.retain(|(_, (window, _))| *window != two);
    }
    assert_eq!(given(&mut app, "morning").1, "brief");
    assert_eq!(given(&mut app, "morning").0, Some(1));
}

/// The app starts a provider anew when its folder changes or the user asks,
/// and says nothing again.
#[test]
fn a_provider_started_anew_goes_on_where_the_last_one_was() {
    let mut app = App::open(&["brief"]);
    app.script.lock().unwrap().wake = json!(i64::MAX);
    app.hears(
        "brief#copy",
        &json!({ "by": { "plugin": "brief", "mod": "brief" }, "msg": daily() }),
    );
    app.asked();
    app.again();
    assert!(app.jobs.needs_tick(), "the next run is forgotten");
    let asked = std::mem::take(&mut app.script.lock().unwrap().asked);
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (&asked[0].0[..], &asked[0].1["reopen"]),
        ("jobs_roster", &json!(false))
    );
    // Neither the page nor a plugin has it withhold the jobs, or do what is
    // being done again.
    let page = json!({ "app": true, "msg": { "show": true } });
    app.hears("schedules", &page);
    assert_eq!(app.asked(), ["jobs_list"]);
    app.told();
    let by = json!({ "plugin": "brief", "mod": "brief" });
    app.hears("brief", &json!({ "by": by, "msg": { "cancel": "other" } }));
    assert_eq!(app.told()[0].2["ok"], true);
    assert_eq!(given(&mut app, "morning").1, "brief#copy");

    // With no window left the app may be over: the next one says all of it.
    app.hears("", &json!({ "closed": true }));
    app.again();
    assert!(app.jobs.known.allowed.is_empty());
}

#[test]
fn nothing_ticks_without_a_job_or_a_window() {
    let mut app = App::open(&["brief"]);
    app.plugin(daily());
    assert!(!app.jobs.needs_tick(), "no time to come");
    app.script.lock().unwrap().wake = json!(i64::MAX);
    app.plugin(daily());
    assert!(app.jobs.needs_tick());
    // Only to see whether the machine slept: nothing is asked.
    assert_eq!(app.jobs.next_tick(), Some(Duration::from_secs(300)));
    app.asked();
    app.jobs.tick(&app.host);
    assert!(app.asked().is_empty());
    app.hears("", &json!({ "closed": true }));
    assert!(!app.jobs.needs_tick());
}

/// Two copies of the app may run on one profile: a job one of them asked for
/// must not wait for the other to be started anew.
#[test]
fn what_another_copy_of_the_app_changed_is_heard() {
    let mut app = App::open(&["brief"]);
    app.plugin(json!({ "schedule": "mine", "every": 3600 }));
    assert!(!app.jobs.needs_tick());
    let folder = app.folder.path().join("a.jobs-bell");
    let rings = |app: &mut App, from: &str| {
        std::fs::write(folder.join(from), from).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        app.asked();
        while app.asked().is_empty() {
            assert!(Instant::now() < until, "it heard nothing");
            std::thread::sleep(Duration::from_millis(20));
            // The app ticks it as the bell wakes it.
            app.jobs.tick(&app.host);
        }
    };
    app.script.lock().unwrap().wake = json!(super::worker::now() + 900);
    rings(&mut app, "another");
    assert!(app.jobs.needs_tick());

    // Nor is it missed as the provider is started anew, or after that.
    app.script.lock().unwrap().wake = Value::Null;
    rings(&mut app, "another");
    assert!(!app.jobs.needs_tick());
    app.script.lock().unwrap().wake = json!(super::worker::now() + 900);
    app.again();
    assert!(app.jobs.needs_tick());
    app.asked();
    rings(&mut app, "one-more");
    assert!(app.jobs.next_tick().unwrap() > Duration::from_secs(60));
}

#[test]
fn a_service_that_fails_is_asked_again_later_each_time() {
    let mut app = App::open(&["brief"]);
    app.plugin(daily());
    app.script.lock().unwrap().broken = true;
    app.script.lock().unwrap().wake = json!(1);
    app.hears("", &json!({ "plugins": [] }));
    let first = app.jobs.next_tick().unwrap();
    assert!(first > Duration::from_secs(3), "{first:?}");
    app.asked();
    // Not before then.
    app.jobs.tick(&app.host);
    assert!(app.asked().is_empty());
    app.hears("", &json!({ "plugins": ["brief"] }));
    assert!(app.jobs.next_tick().unwrap() > first);
}

/// A job is due in an hour as the service fails to hear who may have jobs. It
/// is told once the wait is over, and the app sleeps on either way.
#[test]
fn a_wait_that_is_over_is_not_woken_for_again() {
    let over = |app: &mut App| {
        let (_, wait) = app.jobs.known.hold.unwrap();
        app.jobs.known.hold = Some((Instant::now(), wait));
        assert_eq!(app.jobs.next_tick(), Some(Duration::ZERO));
        app.asked();
        app.jobs.tick(&app.host);
        (app.asked(), app.jobs.next_tick().unwrap())
    };
    let mut app = App::open(&["brief"]);
    app.script.lock().unwrap().wake = json!(super::worker::now() + 3600);
    app.plugin(daily());
    app.script.lock().unwrap().broken = true;
    app.hears("", &json!({ "plugins": [] }));
    let first = app.jobs.next_tick().unwrap();
    let (asked, next) = over(&mut app);
    assert_eq!(asked, ["jobs_roster"]);
    assert!(next > first, "{next:?}");

    app.script.lock().unwrap().broken = false;
    let (asked, next) = over(&mut app);
    assert_eq!(asked, ["jobs_roster"]);
    assert!(next > Duration::from_secs(60), "{next:?}");

    // Told already, by a mod that asked meanwhile say: nothing is left to do.
    app.jobs.known.hold = Some((Instant::now(), first));
    let (asked, next) = over(&mut app);
    assert!(asked.is_empty() && next > Duration::from_secs(60));
}

#[test]
fn only_the_page_that_shows_jobs_manages_them() {
    let mut app = App::open(&["brief"]);
    app.plugin(daily());
    app.asked();
    let delete = json!({ "delete": { "plugin": "brief", "mod": "brief", "name": "morning" } });
    let own = |msg: &Value| json!({ "app": true, "msg": msg });
    app.hears("shell", &own(&delete));
    app.hears("shell", &own(&json!({ "show": true })));
    assert!(app.asked().is_empty() && app.told().is_empty());
    // A plugin of that name is no manager.
    app.hears(
        "schedules",
        &json!({ "by": { "plugin": "schedules", "mod": "schedules" }, "msg": delete }),
    );
    assert_eq!(app.told()[0].2["ok"], false);
    assert!(app.asked().is_empty());

    let page = "schedules#shown/jobs";
    app.hears(page, &own(&json!({ "show": true })));
    let told = app.told();
    assert_eq!(told[0].1, page);
    assert_eq!(told[0].2["plugin_jobs"]["jobs"], json!([]));
    app.asked();
    app.hears(page, &own(&delete));
    assert_eq!(app.asked(), ["jobs_control", "jobs_list"]);
    let allow = json!({ "allow": delete["delete"] });
    app.hears(page, &own(&allow));
    assert_eq!(app.asked(), ["jobs_control", "jobs_list"]);

    // Those deleted come after the others, in a message of their own.
    app.script.lock().unwrap().deleted = vec!["nag"];
    app.told();
    app.hears(page, &own(&delete));
    assert_eq!(app.asked(), ["jobs_control", "jobs_list", "jobs_deleted"]);
    let told = app.told();
    assert_eq!(told[0].2["plugin_jobs"]["deleted"], 1);
    assert_eq!(told[1].2, json!({ "deleted_jobs": ["nag"] }));
    app.script.lock().unwrap().deleted.clear();

    // The page was left: nothing is read or drawn for it anymore.
    app.hears("", &json!({ "gone": "someone-else" }));
    app.plugin(daily());
    assert_eq!(app.asked(), ["jobs_schedule", "jobs_list"]);
    app.hears("", &json!({ "gone": page }));
    app.plugin(daily());
    assert_eq!(app.asked(), ["jobs_schedule"]);
}

#[test]
fn a_plan_is_read_or_refused() {
    let read = |message: Value| plan::read(&message, "Europe/Paris");
    let trigger = |message| read(message).unwrap()["trigger"].take();
    assert_eq!(
        trigger(json!({ "schedule": "a", "every": 3600 })),
        json!({ "kind": "every", "seconds": 3600 })
    );
    // In the week's order, so the same days are the same plan.
    assert_eq!(
        trigger(json!({ "schedule": "a", "daily": "07:30", "days": ["fri", "mon", "fri"] })),
        json!({ "kind": "calendar", "time": "07:30", "zone": "Europe/Paris", "days": ["mon", "fri"] })
    );
    assert_eq!(
        trigger(json!({ "schedule": "a", "at": 1_800_000_000 }))["at"],
        "2027-01-15T08:00:00Z"
    );
    for wrong in [
        json!({ "schedule": "a" }),
        json!({ "schedule": "a", "every": 59 }),
        json!({ "schedule": "a", "every": 60, "at": 5 }),
        json!({ "schedule": "a", "every": 60, "zone": "UTC" }),
        json!({ "schedule": "a", "daily": "9:00" }),
        json!({ "schedule": "a", "daily": "24:00" }),
        json!({ "schedule": "a", "daily": "09:00", "days": ["someday"] }),
        json!({ "schedule": "a", "daily": "09:00", "days": [] }),
        json!({ "schedule": "a b", "every": 60 }),
        json!({ "schedule": "a", "every": 60, "missed": "all" }),
        json!({ "schedule": "a", "every": 60, "data": "x".repeat(20_000) }),
    ] {
        assert!(read(wrong.clone()).is_err(), "{wrong}");
    }
}

#[test]
fn what_a_job_carries_can_be_told() {
    let nested = |depth: usize| (0..depth).fold(json!(1), |inner, _| json!([inner]));
    let mut accepted = 0;
    for data in (0..40).map(nested).chain([json!(vec![1; 7_000])]) {
        let message = json!({ "schedule": "a", "every": 60, "data": data });
        let Ok(plan) = plan::read(&message, "UTC") else {
            continue;
        };
        accepted += 1;
        let run = json!({
            "name": "a", "run": "r", "due": 1, "attempt": 5, "late": 90, "data": plan["data"],
        });
        from_json(&plan::telling("packages/github.com/ada/weather", &run)).unwrap();
    }
    assert!(accepted > 8, "{accepted}");
    let deep = json!({ "schedule": "a", "every": 60, "data": nested(15) });
    assert!(plan::read(&deep, "UTC").unwrap_err().contains("data"));
}

/// Attempts share a run's name, so a late failure has to say whose it is.
#[test]
fn a_run_that_failed_says_which_attempt_did() {
    let mut app = App::open(&["brief"]);
    assert_eq!(app.plugin(daily())["ok"], true);
    app.asked();
    let answer = app.plugin(json!({ "failed": "r" }));
    assert_eq!(
        (&answer["jobs"], &answer["ok"]),
        (&json!("failed"), &json!(false))
    );
    assert!(answer["error"].as_str().unwrap().contains("attempt"));
    assert!(!app.asked().contains(&"jobs_end".to_owned()));
    app.plugin(json!({ "failed": "r", "attempt": 1 }));
    app.plugin(json!({ "done": "r" }));
    let asked = app.asked();
    assert_eq!(
        asked.iter().filter(|one| *one == "jobs_end").count(),
        2,
        "{asked:?}"
    );
}

/// The service does one thing at a time, for every plugin.
#[test]
fn a_plugin_that_asks_too_much_does_not_reach_the_service() {
    let mut app = App::open(&["brief", "other"]);
    for n in 0..super::rate::BURST {
        let answer = app.plugin(json!({ "schedule": "morning", "every": 60, "data": n }));
        assert_eq!(answer["ok"], true, "{answer}");
    }
    app.asked();
    // A few more may be allowed as the clock goes on, never this many.
    let refused = (0..100)
        .map(|_| app.plugin(daily()))
        .find(|answer| answer["ok"] == false)
        .unwrap();
    assert_eq!(
        (&refused["jobs"], &refused["id"]),
        (&json!("schedule"), &json!(7))
    );
    assert!(refused["error"].as_str().unwrap().contains("at once"));
    app.asked();
    let by = json!({ "plugin": "other", "mod": "other" });
    app.hears("other", &json!({ "by": by, "msg": daily() }));
    assert_eq!(app.told().pop().unwrap().2["ok"], true);
    assert!(app.asked().contains(&"jobs_schedule".to_owned()));
}

#[test]
fn where_jobs_were_asked_for_is_kept_of_so_many() {
    let mut app = App::open(&["brief"]);
    let by = json!({ "plugin": "brief", "mod": "brief" });
    let place = (app.host.origin(), "brief#shown".to_owned());
    for n in 0..MAX_ASKED + 5 {
        app.jobs.known.rates = Default::default();
        let message = json!({ "schedule": format!("job-{n}"), "daily": "09:00" });
        app.jobs
            .act(place.clone(), "schedule", &by, &message)
            .unwrap();
    }
    let asked = &app.jobs.known.asked["brief"];
    assert_eq!(asked.len(), MAX_ASKED);
    assert_eq!(asked[0].0.1, "job-5", "the oldest go first");
}

#[test]
fn no_profile_has_the_jobs_of_an_app_without_one() {
    let names = ["default", "chat", "simple"];
    assert!(names.iter().all(|name| store(Some(name)) != store(None)));
}
