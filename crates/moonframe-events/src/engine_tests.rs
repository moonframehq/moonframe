//! The engine against a host that keeps what it is given and answers as the
//! services do: what it says after a push, a pull, and a time away.

use {
    super::*,
    moonframe_provider::native::{Host, enter},
    serde_json::{from_str, to_string},
    std::{
        cell::{Cell, RefCell},
        rc::Rc,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// 2026-07-01 08:00 UTC.
pub(super) const NOW: u64 = 1_782_892_800;
const HOUR: u64 = 3600;

#[derive(Default)]
pub(super) struct Desk {
    pub(super) kept: RefCell<BTreeMap<String, Value>>,
    pub(super) secrets: RefCell<BTreeMap<String, Value>>,
    /// Requests, by method, with the id each was given.
    pub(super) asked: RefCell<Vec<(String, u64, Value)>>,
    pub(super) ids: Cell<u64>,
    /// The disk is full.
    pub(super) full: Cell<bool>,
    /// Asked with the GitHub account: path and tag.
    pub(super) read: Arc<Mutex<Vec<(String, String)>>>,
    pub(super) signed_out: Cell<bool>,
}

impl Host for Desk {
    fn log(&self, _: &str) {}

    fn system_load(&self) -> Result<String, String> {
        Err("none".to_owned())
    }

    fn host_call(&self, capability: &str, method: &str, args: &str) -> Result<String, String> {
        let args: Value = from_str(args).map_err(|error| error.to_string())?;
        let kept = if capability == "secrets" {
            &self.secrets
        } else {
            &self.kept
        };
        let key = args["key"]
            .as_str()
            .or(args["name"].as_str())
            .unwrap_or("")
            .to_owned();
        let answer = match (capability, method) {
            ("http", _) => {
                self.ids.set(self.ids.get() + 1);
                self.asked
                    .borrow_mut()
                    .push((method.to_owned(), self.ids.get(), args));
                json!({ "id": self.ids.get() })
            },
            (_, "get") => json!({ "value": kept.borrow().get(&key) }),
            (_, "set") if self.full.get() => return Err("the disk is full".to_owned()),
            (_, "set") => {
                kept.borrow_mut().insert(key, args["value"].clone());
                json!({})
            },
            (_, "delete") => {
                kept.borrow_mut().remove(&key);
                json!({})
            },
            _ => {
                let (prefix, after) = (text(&args, "prefix"), text(&args, "after"));
                let kept = kept.borrow();
                let keys = kept
                    .keys()
                    .filter(|key| key.starts_with(prefix) && key.as_str() > after);
                json!({ "keys": keys.take(1000).collect::<Vec<_>>() })
            },
        };
        to_string(&answer).map_err(|error| error.to_string())
    }
}

impl Desk {
    /// The newest request made by `method` whose address holds `part`.
    pub(super) fn last(&self, method: &str, part: &str) -> Option<(u64, Value)> {
        let asked = self.asked.borrow();
        let found = asked
            .iter()
            .rev()
            .find(|(how, _, args)| how == method && text(args, "url").contains(part));
        found.map(|(_, id, args)| (*id, args.clone()))
    }
}

/// GitHub, signed in to: what it is asked, in the desk's list with the rest.
struct Account(Arc<Mutex<Vec<(String, String)>>>, Arc<AtomicBool>);

impl SignedIn for Account {
    fn ready(&self) -> bool {
        self.1.load(Ordering::SeqCst)
    }

    fn read(&self, path: &str, tag: &str) -> Result<(), String> {
        (self.0.lock().unwrap()).push((path.to_owned(), tag.to_owned()));
        Ok(())
    }
}

/// An app run on `desk`: what it holds ends with it, what it kept does not.
pub(super) struct App {
    pub(super) desk: Rc<Desk>,
    pub(super) console: Engine,
}

impl App {
    pub(super) fn start(desk: &Rc<Desk>, now: u64) -> Self {
        let console = enter(desk.clone(), || {
            let signed = Arc::new(AtomicBool::new(!desk.signed_out.get()));
            Engine::start("relay.test", Box::new(Account(desk.read.clone(), signed))).unwrap()
        });
        let mut app = Self {
            desk: desk.clone(),
            console,
        };
        app.console.called = now;
        app.console.kept = now;
        app.at(now);
        app
    }

    pub(super) fn run<R>(&mut self, call: impl FnOnce(&mut Engine) -> R) -> R {
        enter(self.desk.clone(), || call(&mut self.console))
    }

    pub(super) fn at(&mut self, now: u64) -> Value {
        self.run(|console| {
            console.go_on(now);
            published(console, "", now)
        })
    }

    pub(super) fn say(&mut self, said: &Value, now: u64) -> Value {
        self.run(|console| console.say("window-7", said, now))
            .unwrap();
        self.at(now)
    }

    pub(super) fn add(&mut self, wanted: &Value, now: u64) -> String {
        let id = self.run(|console| console.add(wanted, now)).unwrap();
        self.at(now);
        id
    }

    pub(super) fn told(&mut self, told: &Value, now: u64) -> Value {
        self.run(|console| console.answered(told, now));
        self.at(now)
    }

    /// Answers the newest request to an address with `part` in it.
    pub(super) fn answer(&mut self, part: &str, body: &Value, now: u64) -> Value {
        let read = self
            .desk
            .read
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(path, _)| path.contains(part))
            .cloned();
        if let Some((_, tag)) = read {
            return self.told(&json!({ "tag": tag, "status": 200, "body": body }), now);
        }
        let (id, args) = self
            .desk
            .last("send", part)
            .unwrap_or_else(|| panic!("nobody asked for {part}"));
        self.told(
            &json!({ "id": id, "tag": args["tag"], "status": 200, "body": body.to_string() }),
            now,
        )
    }

    /// The paths asked for with the GitHub account.
    fn paths(&self) -> Vec<String> {
        let read = self.desk.read.lock().unwrap();
        read.iter().map(|(path, _)| path.clone()).collect()
    }

    /// Opens the ntfy stream, or says a message on it.
    pub(super) fn ntfy(&mut self, message: &Value, now: u64) -> Value {
        let (id, args) = self.desk.last("stream", "ntfy.sh").unwrap();
        self.told(
            &json!({ "id": id, "tag": args["tag"], "status": 200, "data": message.to_string() }),
            now,
        )
    }

    fn relay_ready(&mut self, now: u64) {
        let (id, _) = self.desk.last("websocket", "/v1/listen").unwrap();
        for said in [
            json!({ "t": "ready" }),
            json!({ "t": "status", "status": "ok" }),
        ] {
            self.told(
                &json!({ "id": id, "tag": "relay", "text": said.to_string() }),
                now,
            );
        }
    }

    pub(super) fn deliver(
        &mut self,
        source: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        now: u64,
    ) -> u16 {
        let live = self
            .console
            .sources
            .iter()
            .find(|live| live.source.id == source)
            .unwrap();
        let delivery = crate::relay::Delivery {
            token: live.private.hook.clone(),
            headers: headers
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            received_at: now,
            body: body.to_vec(),
        };
        self.run(|console| console.delivered(&delivery, now))
    }

    fn github(&mut self, source: &str, run: &Value, now: u64) -> u16 {
        let body = json!({ "workflow_run": run, "repository": run["repository"] }).to_string();
        let signature = self.signature(source, body.as_bytes());
        let headers = [
            ("X-GitHub-Event", "workflow_run"),
            ("X-Hub-Signature-256", signature.as_str()),
        ];
        self.deliver(source, &headers, body.as_bytes(), now)
    }

    fn signature(&self, source: &str, body: &[u8]) -> String {
        use hmac::{Hmac, KeyInit as _, Mac as _};
        let live = self
            .console
            .sources
            .iter()
            .find(|live| live.source.id == source)
            .unwrap();
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(live.private.secret.as_bytes()).unwrap();
        mac.update(body);
        let bytes = mac.finalize().into_bytes();
        bytes
            .iter()
            .fold("sha256=".to_owned(), |hex, byte| format!("{hex}{byte:02x}"))
    }
}

/// What one who may read all sees, with the words it looks for.
fn published(engine: &Engine, words: &str, now: u64) -> Value {
    engine.view(
        &Look {
            words,
            sees: &|_| true,
        },
        now,
    )
}

fn run(id: u64, conclusion: Option<&str>, at: u64) -> Value {
    json!({
        "id": id, "run_attempt": 1, "name": "CI", "workflow_id": 7, "head_branch": "main",
        "status": if conclusion.is_some() { "completed" } else { "in_progress" }, "conclusion": conclusion,
        "created_at": time::text(at - 60), "run_started_at": time::text(at - 60), "updated_at": time::text(at),
        "display_title": "Fix the tap", "html_url": format!("https://github.com/acme/tap/actions/runs/{id}"),
        "pull_requests": [], "repository": { "full_name": "acme/tap", "default_branch": "main" },
    })
}

pub(super) fn states(out: &Value, list: &str) -> Vec<String> {
    let all = out[list].as_array().unwrap();
    all.iter()
        .map(|one| text(one, "state").to_owned())
        .collect()
}

const GITHUB: &str = r#"{ "kind": "github", "repos": "acme/tap" }"#;

fn github(app: &mut App, now: u64) -> String {
    app.add(&from_str(GITHUB).unwrap(), now)
}

pub(super) fn said(id: &str, topic: &str, at: u64, message: &str) -> Value {
    json!({ "id": id, "time": at, "event": "message", "topic": topic, "message": message })
}

#[test]
fn a_failed_run_stands_until_one_passes() {
    let mut app = App::start(&Rc::default(), NOW);
    let source = github(&mut app, NOW);
    assert_eq!(app.github(&source, &run(1, None, NOW), NOW), 202);
    assert_eq!(states(&app.at(NOW), "problems"), Vec::<String>::new());
    assert_eq!(
        app.github(&source, &run(1, Some("failure"), NOW + 60), NOW + 60),
        202
    );
    let out = app.at(NOW + 60);
    assert_eq!(states(&out, "problems"), ["fail"]);
    // The end took the place of the start.
    assert_eq!(states(&out, "lines"), ["fail"]);
    assert_eq!(
        app.github(&source, &run(2, Some("success"), NOW + 120), NOW + 120),
        202
    );
    let out = app.at(NOW + 120);
    assert_eq!(states(&out, "problems"), Vec::<String>::new());
    assert_eq!(states(&out, "lines"), ["ok", "fail"]);
}

#[test]
fn a_run_is_named_by_its_pull_request_only_where_it_is_of_one() {
    let mut app = App::start(&Rc::default(), NOW);
    let source = github(&mut app, NOW);
    let mut one = run(1, Some("success"), NOW);
    one["pull_requests"] = json!([{ "number": 9 }]);
    one["event"] = json!("schedule");
    app.github(&source, &one, NOW);
    assert_eq!(app.at(NOW)["lines"][0]["title"], "tap main");
    (one["id"], one["event"]) = (json!(2), json!("pull_request"));
    app.github(&source, &one, NOW);
    assert_eq!(
        app.console
            .log
            .get(&kept_as(&source, "gh:2:1"))
            .unwrap()
            .title,
        "tap #9"
    );
}

#[test]
fn a_cancelled_run_leaves_nothing() {
    let mut app = App::start(&Rc::default(), NOW);
    let source = github(&mut app, NOW);
    app.github(&source, &run(1, None, NOW), NOW);
    app.github(&source, &run(1, Some("cancelled"), NOW + 5), NOW + 5);
    assert_eq!(app.at(NOW + 5)["lines"], json!([]));
    assert!(
        !app.desk
            .kept
            .borrow()
            .keys()
            .any(|key| key.starts_with("event/"))
    );
}

#[test]
fn only_the_service_itself_is_believed() {
    let mut app = App::start(&Rc::default(), NOW);
    let source = github(&mut app, NOW);
    let headers = [
        ("x-github-event", "workflow_run"),
        ("x-hub-signature-256", "sha256=00"),
    ];
    assert_eq!(app.deliver(&source, &headers, b"{}", NOW), 401);
    let form = b"payload=%7B%7D";
    let signature = app.signature(&source, form);
    assert_eq!(
        app.deliver(&source, &[("x-hub-signature-256", &signature)], form, NOW),
        415
    );
    let nobody = crate::relay::Delivery {
        token: "x".into(),
        headers: vec![],
        received_at: NOW,
        body: vec![],
    };
    assert_eq!(app.run(|console| console.delivered(&nobody, NOW)), 404);
}

#[test]
fn a_webhook_that_cannot_be_kept_is_not_said_to_have_come() {
    let mut app = App::start(&Rc::default(), NOW);
    let source = github(&mut app, NOW);
    app.desk.full.set(true);
    assert_eq!(app.github(&source, &run(1, Some("failure"), NOW), NOW), 503);
    app.desk.full.set(false);
    assert_eq!(app.github(&source, &run(1, Some("failure"), NOW), NOW), 202);
    assert_eq!(states(&app.at(NOW), "problems"), ["fail"]);
}

#[test]
fn a_night_away_is_read_back_and_nothing_is_told_twice() {
    let desk = Rc::<Desk>::default();
    let mut app = App::start(&desk, NOW);
    let source = github(&mut app, NOW);
    app.answer("/runs?", &json!({ "workflow_runs": [] }), NOW);
    app.github(&source, &run(1, Some("success"), NOW), NOW);
    drop(app);

    let morning = NOW + 10 * HOUR;
    let mut app = App::start(&desk, morning);
    assert_eq!(states(&app.at(morning), "lines"), ["ok"]);
    // With the account alone: nothing of it goes through the app's own http.
    let first = "/repos/acme/tap/actions/runs?per_page=30&page=1";
    assert_eq!(app.paths().last().unwrap(), first);
    assert!(desk.last("send", "github").is_none());
    // A full page that does not go back far enough is followed by another.
    let page = |from: u64| -> Vec<Value> {
        (from..from + 30)
            .map(|id| run(id, Some("success"), morning - id))
            .collect()
    };
    app.answer("/runs?", &json!({ "workflow_runs": page(100) }), morning);
    assert_eq!(app.console.sources[0].source.caught_up, NOW);
    let last = [
        run(3, Some("failure"), NOW + HOUR),
        run(1, Some("success"), NOW),
    ];
    let out = app.answer("page=2", &json!({ "workflow_runs": last }), morning);
    assert_eq!(app.console.sources[0].source.caught_up, morning);
    assert_eq!(app.console.log.of(&source, State::Ok).len(), 31);
    // The failure of the night is there, and was followed by a pass.
    assert_eq!(states(&out, "problems"), Vec::<String>::new());
    assert_eq!(app.console.log.of(&source, State::Fail).len(), 1);
}

#[test]
fn a_reading_cut_short_is_begun_again_from_the_same_place() {
    let desk = Rc::<Desk>::default();
    let mut app = App::start(&desk, NOW);
    let source = github(&mut app, NOW);
    app.answer("/runs?", &json!({ "workflow_runs": [] }), NOW);
    let morning = NOW + 10 * HOUR;
    let mut app = App::start(&desk, morning);
    let page: Vec<Value> = (100..130)
        .map(|id| run(id, Some("success"), morning - id))
        .collect();
    app.answer("/runs?", &json!({ "workflow_runs": page }), morning);
    drop(app);
    let app = App::start(&desk, morning + 60);
    assert!(app.paths().last().unwrap().ends_with("page=1"));
    assert_eq!(app.console.sources[0].source.caught_up, NOW);
    assert_eq!(app.console.log.of(&source, State::Ok).len(), 30);
}

#[test]
fn sleep_opens_everything_anew() {
    let mut app = App::start(&Rc::default(), NOW);
    github(&mut app, NOW);
    app.add(&json!({ "kind": "ntfy", "topic": "attic" }), NOW);
    app.relay_ready(NOW);
    app.ntfy(&json!({ "event": "open" }), NOW);
    let count = |app: &App, how: &str| {
        app.desk
            .asked
            .borrow()
            .iter()
            .filter(|(method, ..)| method == how)
            .count()
    };
    let before = (count(&app, "websocket"), count(&app, "stream"));
    app.at(NOW + 30);
    assert_eq!((count(&app, "websocket"), count(&app, "stream")), before);
    let out = app.at(NOW + 8 * HOUR);
    assert_eq!(
        (count(&app, "websocket"), count(&app, "stream")),
        (before.0 + 1, before.1 + 1)
    );
    assert_ne!(out["sources"][0]["status"], "live");
    // ntfy is asked for what it kept since the last time.
    let (_, asked) = app.desk.last("stream", "ntfy.sh").unwrap();
    assert!(text(&asked, "url").ends_with(&format!("attic/json?since={}", NOW - 300)));
}

#[test]
fn a_silent_relay_is_left() {
    let mut app = App::start(&Rc::default(), NOW);
    github(&mut app, NOW);
    app.relay_ready(NOW);
    assert!(app.console.relay.ready);
    for late in (15..=165).step_by(15) {
        app.at(NOW + late);
    }
    assert!(!app.console.relay.ready);
}

#[test]
fn what_nobody_kept_is_said_to_be_missing() {
    let desk = Rc::<Desk>::default();
    let mut app = App::start(&desk, NOW);
    app.add(&json!({ "kind": "webhook", "title": "Backups" }), NOW);
    app.relay_ready(NOW);
    app.at(NOW + 15);
    app.run(|console| console.keep_sources());
    let morning = NOW + 9 * HOUR;
    let mut app = App::start(&desk, morning);
    app.relay_ready(morning);
    let out = app.at(morning);
    assert_eq!(
        out["sources"][0]["gap"],
        json!({ "from": NOW + 15, "to": morning })
    );
    assert!(text(&out["lines"][0], "text").starts_with("nothing was heard for 8 h"));
    let source = app.console.sources[0].source.id.clone();
    app.console.seen(&source);
    assert_eq!(app.at(morning)["sources"][0]["gap"], Value::Null);
}

const ALERT: &str = "g1\thttps://graf.test/\t1\nfiring\t2026-07-01T07:50:00Z\t0001-01-01T00:00:00Z\tf1\tl:alertname=Disk used\tl:instance=build-1\tv:A=95.2\tv:C=1\ts:Disk over 90%";

#[test]
fn grafana_tells_of_an_alert_its_past_and_its_end() {
    let desk = Rc::<Desk>::default();
    let mut app = App::start(&desk, NOW);
    let source = app.add(
        &json!({ "kind": "grafana", "topic": "graf", "base": "https://graf.test", "token": "t" }),
        NOW,
    );
    app.ntfy(&json!({ "event": "open" }), NOW);
    let out = app.ntfy(&said("a", "graf", NOW, ALERT), NOW);
    let problem = &out["problems"][0];
    assert_eq!(
        (text(problem, "title"), text(problem, "text")),
        ("Disk used", "build-1 95% · Disk over 90%")
    );
    assert_eq!(
        problem["members"][0],
        json!({ "name": "build-1", "value": 95.2, "percent": true, "since": NOW - 600, "seen": NOW })
    );
    // Its records tell of the same alert, under a number of their own.
    let change = json!([{
        "id": 9, "alertName": "Disk used", "newState": "Alerting", "prevState": "Pending", "time": (NOW - 590) * 1000,
        "text": "Disk used {alertname=Disk used, instance=build-1} - A=95.200000, C=1", "data": { "values": { "A": 95.2 } },
    }]);
    app.answer("/api/annotations", &change, NOW);
    let firing = json!([{
        "startsAt": "2026-07-01T09:50:00.000+02:00", "fingerprint": "f1",
        "labels": { "alertname": "Disk used", "instance": "build-1" }, "annotations": { "__values__": "{\"A\":95.5}" },
    }]);
    let out = app.answer("/v2/alerts", &firing, NOW);
    assert_eq!(out["lines"].as_array().unwrap().len(), 1);
    assert_eq!(app.console.log.of(&source, State::Fire).len(), 1);
    // It ended while nobody listened, and no record says so.
    let later = NOW + 30 * HOUR;
    let mut app = App::start(&desk, later);
    app.answer("/api/annotations", &json!([]), later);
    let out = app.answer("/v2/alerts", &json!([]), later);
    assert_eq!(out["problems"], json!([]));
    assert_eq!(states(&out, "lines"), ["ok", "fire"]);
}

#[test]
fn more_alerts_than_a_message_holds_are_read_back_at_once() {
    let mut app = App::start(&Rc::default(), NOW);
    app.add(
        &json!({ "kind": "grafana", "topic": "graf", "base": "https://graf.test", "token": "t" }),
        NOW,
    );
    app.answer("/api/annotations", &json!([]), NOW);
    app.answer("/v2/alerts", &json!([]), NOW);
    app.ntfy(
        &said("a", "graf", NOW, &ALERT.replace("\t1\n", "\t40\n")),
        NOW + 20,
    );
    assert!(app.console.pulling.is_some());
}

#[test]
fn cloudflare_is_read_from_its_webhook_and_its_history() {
    let mut app = App::start(&Rc::default(), NOW);
    let account = json!({ "kind": "cloudflare", "topic": "cf", "account": "abc", "token": "t" });
    app.add(&account, NOW);
    let ts = NOW - 30;
    let message = format!(
        "c1\tTunnel\ttunnel_health_event\tALERT_STATE_EVENT_START\tz1\t{ts}\nattic is down"
    );
    let out = app.ntfy(&said("a", "cf", NOW, &message), NOW);
    assert_eq!(states(&out, "problems"), ["fire"]);
    let history = json!({ "result": [
        { "name": "Tunnel", "alert_type": "tunnel_health_event", "sent": time::text(ts + 5), "description": "attic is down" },
        { "name": "Certificate", "alert_type": "ssl", "sent": time::text(NOW - HOUR), "description": "renewed" },
    ]});
    let out = app.answer("/alerting/v3/history", &history, NOW);
    assert_eq!(states(&out, "lines"), ["fire", "info"]);
    let message =
        format!("c1\tTunnel\ttunnel_health_event\tALERT_STATE_EVENT_END\tz1\t{NOW}\nattic is up");
    assert_eq!(
        app.ntfy(&said("b", "cf", NOW, &message), NOW)["problems"],
        json!([])
    );
}

#[test]
fn a_service_that_refuses_is_left_alone_for_a_while() {
    let mut app = App::start(&Rc::default(), NOW);
    github(&mut app, NOW);
    let (_, tag) = app.desk.read.lock().unwrap().last().unwrap().clone();
    let out = app.told(&json!({ "tag": tag, "status": 403, "body": {} }), NOW);
    assert_eq!(out["sources"][0]["status"], "error");
    let asked = app.paths().len();
    for late in (60..=840).step_by(60) {
        app.at(NOW + late);
    }
    assert_eq!(app.paths().len(), asked);
}

#[test]
fn github_is_read_as_anyone_until_the_user_signs_in() {
    let desk = Rc::<Desk>::default();
    desk.signed_out.set(true);
    let mut app = App::start(&desk, NOW);
    github(&mut app, NOW);
    let (id, asked) = desk.last("send", "api.github.com").unwrap();
    assert_eq!(asked["headers"]["Authorization"], Value::Null);
    assert!(app.paths().is_empty());
    let out = app.told(
        &json!({ "id": id, "tag": asked["tag"], "status": 404, "body": "{}" }),
        NOW,
    );
    assert!(text(&out["sources"][0], "error").contains("sign in"));
    // Signing in reads it back at once, with the account.
    let signed = Arc::new(AtomicBool::new(true));
    app.console.github = Box::new(Account(desk.read.clone(), signed));
    app.at(NOW + 15);
    assert_eq!(app.paths().len(), 1);
    assert!(app.console.managed(None)["github"] == true);
}

#[test]
fn a_mod_can_say_something_but_pass_for_nobody() {
    let mut app = App::start(&Rc::default(), NOW);
    let source = github(&mut app, NOW);
    app.github(&source, &run(1, Some("failure"), NOW), NOW);
    let say = |title: &str, state: &str| json!({ "title": title, "state": state, "text": "nightly", "url": "file:///etc/passwd" });
    app.say(&say("Backup", "failed"), NOW + 30);
    let out = app.say(&say("Backup", "failed"), NOW + 60);
    assert_eq!(states(&out, "problems"), ["fire", "fail"]);
    assert_eq!(out["lines"][0]["times"].as_u64(), Some(2));
    assert_eq!(out["lines"][0]["url"], Value::Null);
    let id = text(&out["problems"][0], "id").to_owned();
    app.run(|console| console.snooze(&id, Some(1.0), NOW + 60));
    assert_eq!(app.at(NOW + 60)["problems"][0]["snoozed"], NOW + 60 + HOUR);
    let out = app.say(&say("Backup", "ok"), NOW + 120);
    assert_eq!(states(&out, "problems"), ["fail"]);
    let found = |words: &str| {
        published(&app.console, words, NOW)["lines"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!((found("backup nightly"), found("attic")), (2, 0));
    // The very names of a service's own clear nothing of it.
    let forged = json!({ "title": "tap main", "state": "ok", "key": "acme/tap/7/main", "event_id": "gh:1:1" });
    let out = app.say(&forged, NOW + 180);
    assert_eq!(states(&out, "problems"), ["fail"]);
}

#[test]
fn a_secret_is_shown_only_on_the_page_that_sets_it_up() {
    let mut app = App::start(&Rc::default(), NOW);
    let source = github(&mut app, NOW);
    let secret = app.console.sources[0].private.secret.clone();
    let out = app.console.managed(Some(&source));
    assert_eq!(text(&out["setup"], "secret"), secret);
    assert!(text(&out["setup"], "url").starts_with("https://relay.test/hooks/"));
    for out in [app.console.managed(None), app.at(NOW)] {
        let out = out.to_string();
        assert!(!out.contains(&secret) && !out.contains("/hooks/"));
    }
    app.run(|console| console.remove(&source));
    assert_eq!(app.at(NOW)["sources"], json!([]));
    let kept = format!("source-{source}");
    assert!(!app.desk.secrets.borrow().contains_key(&kept));
    // Connected again, the addresses given out elsewhere stay good.
    let identity = app.desk.secrets.borrow()["relay"].clone();
    let mut later = App::start(&app.desk, NOW);
    github(&mut later, NOW);
    assert_eq!(later.desk.secrets.borrow()["relay"], identity);
}

#[test]
fn one_reader_sees_only_the_sources_it_may() {
    let mut app = App::start(&Rc::default(), NOW);
    let source = github(&mut app, NOW);
    app.github(&source, &run(1, Some("failure"), NOW), NOW);
    app.say(&json!({ "title": "Backup", "state": "failed" }), NOW);
    let hidden = app.console.view(
        &Look {
            words: "",
            sees: &|one| one != source,
        },
        NOW,
    );
    assert_eq!(states(&hidden, "problems"), ["fire"]);
    assert_eq!(hidden["lines"].as_array().unwrap().len(), 1);
    assert_eq!(hidden["sources"], json!([]));
    assert!(!hidden.to_string().contains("tap"));
}

#[test]
fn what_is_over_the_limit_goes_but_never_what_stands() {
    let mut log = Log::default();
    log.add(Event::new("old", 1, State::Fail, "gate"));
    for at in 0..=crate::log::MOST as u64 {
        log.add(Event::new(
            format!("x:{at}"),
            10 + at,
            State::Ok,
            format!("t{at}"),
        ));
    }
    assert_eq!(log.trim(NOW), ["x:0", "x:1"]);
    assert!(log.get("old").is_some());
}

#[test]
fn times_are_read_and_written() {
    assert_eq!(time::text(NOW), "2026-07-01T08:00:00Z");
    assert_eq!(time::parse("2026-07-01T10:00:00.123+02:00"), Some(NOW));
    assert_eq!(time::parse("0001-01-01T00:00:00Z"), None);
    assert_eq!(time::parse("soon"), None);
}
