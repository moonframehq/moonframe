//! The provider as an app runs it.

#![allow(clippy::unwrap_used)]

use {
    super::*,
    moonframe_providers::Event as Said,
    std::{
        sync::Arc,
        time::{Duration, Instant},
    },
};

pub(super) struct Rig {
    pub(super) events: Events,
    pub(super) host: Handle,
    pub(super) heard: mpsc::Receiver<Said>,
}

impl Rig {
    pub(super) fn new(folder: &Path) -> Self {
        let (sender, heard) = mpsc::channel();
        let sender = Mutex::new(sender);
        let said: moonframe_providers::Events = Arc::new(move |event| {
            let _ = sender.lock().unwrap().send(event);
        });
        let host = Handle::new("events", folder, Data::Nil, said);
        let mut events = Events::new(folder.join("events.sqlite"));
        events.start(&host).unwrap();
        Self {
            events,
            host,
            heard,
        }
    }

    fn say(&mut self, from: &str, message: Value) {
        let message = json!({ "by": { "mod": from }, "msg": message });
        let message = from_json(&message).unwrap();
        self.events.receive(&self.host, from, message);
    }

    /// As a page of the app's own asks.
    fn show(&mut self, asked: Value) {
        let message = json!({ "by": { "mod": "log", "app": true }, "msg": { "show": asked } });
        let message = from_json(&message).unwrap();
        self.events.receive(&self.host, "log", message);
    }

    /// The log as the page is told it, once it is as `right` says.
    fn log(&self, right: impl Fn(&Value) -> bool) -> Value {
        loop {
            let log = self.hear("log")["log"].take();
            if right(&log) {
                return log;
            }
        }
    }

    /// The next message for `to`.
    fn hear(&self, to: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if let Said::Sent { to: at, msg, .. } = self.heard.recv_timeout(left).unwrap()
                && at == to
            {
                let msg = to_json(&msg);
                // An event says whose it is, and the log that it is a page's,
                // for the app alone.
                let sealed = msg.get("package").or(msg.get("app"));
                let inside = sealed.and(msg.get("msg"));
                return inside.cloned().unwrap_or(msg);
            }
        }
    }
}

#[test]
fn it_tells_followers_and_who_watches_and_shares_no_payload() {
    let folder = tempfile::tempdir().unwrap();
    let watched = crate::watch();
    let mut rig = Rig::new(folder.path());
    let Said::Published { data, .. } = rig.heard.recv().unwrap() else {
        panic!("published nothing");
    };
    // The sample `types.luau` is checked against.
    let sample = include_str!("../../../../app/providers/events/published.json");
    let sample: Value = serde_json::from_str(sample).unwrap();
    assert_eq!(to_json(&data), sample);
    rig.say("dash", json!({ "follow": "weather/told" }));
    rig.say(
        "weather",
        json!({ "publish": "told", "data": [1, 2], "id": "a" }),
    );
    assert_eq!(
        rig.hear("weather"),
        json!({ "events": "publish", "id": "a", "ok": true, "seq": 1 })
    );
    let event = rig.hear("dash");
    assert_eq!(event["event"]["data"], json!([1, 2]));
    // Other tests publish too.
    let told = watched.iter().find_map(|news| match news {
        crate::News::Published(event) if event.stream == "weather/told" => Some(event.by),
        _ => None,
    });
    assert_eq!(told.unwrap(), "weather");
}

/// Two copies of the app may run on one profile.
#[test]
fn a_follower_hears_what_another_copy_of_the_app_publishes() {
    let folder = tempfile::tempdir().unwrap();
    let (mut one, mut two) = (Rig::new(folder.path()), Rig::new(folder.path()));
    one.say("dash", json!({ "follow": "weather/reading", "id": 1 }));
    one.hear("dash");
    for seq in 1..4 {
        two.say("weather", json!({ "publish": "reading" }));
        assert_eq!(one.hear("dash")["event"]["seq"], seq);
        one.say("dash", json!({ "ack": "weather/reading", "seq": seq }));
    }
}

#[test]
fn a_provider_that_replaces_it_goes_on_with_its_followers() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(folder.path());
    rig.say("dash", json!({ "follow": "weather/reading", "id": 1 }));
    rig.hear("dash");
    drop(rig);
    // The mods did not start again, so none follows again.
    let mut rig = Rig::new(folder.path());
    rig.say("weather", json!({ "publish": "reading" }));
    assert_eq!(rig.hear("dash")["event"]["seq"], 1);
}

#[test]
fn a_page_that_shows_the_log_goes_on_as_the_provider_is_replaced() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(folder.path());
    rig.say("weather", json!({ "publish": "reading" }));
    rig.show(json!({ "stream": "weather/reading" }));
    rig.log(shows(1));
    drop(rig);
    // As it asked, though it did not ask again, and at once.
    let mut rig = Rig::new(folder.path());
    rig.log(shows(1));
    rig.say("cups", json!({ "publish": "cup" }));
    rig.say("weather", json!({ "publish": "reading" }));
    rig.log(shows(2));
    // One that left before is not told.
    rig.say("log", json!({ "show": false }));
    drop(rig);
    let mut rig = Rig::new(folder.path());
    rig.say("weather", json!({ "publish": "reading", "id": 1 }));
    rig.hear("weather");
    thread::sleep(Duration::from_millis(600));
    let told = |said| matches!(said, Said::Sent { to, .. } if to == "log");
    assert!(!rig.heard.try_iter().any(told));
}

#[test]
fn a_store_that_cannot_open_says_so() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("events.sqlite")).unwrap();
    let mut rig = Rig::new(folder.path());
    let Said::Published { data, .. } = rig.heard.recv().unwrap() else {
        panic!("published nothing");
    };
    assert_eq!(to_json(&data)["available"], false);
    rig.say("weather", json!({ "publish": "reading", "id": 4 }));
    let answer = rig.hear("weather");
    assert_eq!((&answer["ok"], &answer["id"]), (&json!(false), &json!(4)));
    assert!(answer["error"].is_string());
}

fn seen(log: &Value) -> Vec<String> {
    let events = log["events"].as_array().unwrap();
    let name = |one: &Value| format!("{} {}", one["stream"].as_str().unwrap(), one["seq"]);
    events.iter().map(name).collect()
}

fn shows(count: usize) -> impl Fn(&Value) -> bool {
    move |log| {
        log["events"]
            .as_array()
            .is_some_and(|all| all.len() == count)
    }
}

#[test]
fn the_app_s_page_sees_every_event_and_what_comes_while_it_shows() {
    let folder = tempfile::tempdir().unwrap();
    let (mut rig, mut copy) = (Rig::new(folder.path()), Rig::new(folder.path()));
    rig.show(json!({}));
    assert_eq!(seen(&rig.log(|_| true)), [""; 0]);
    let high = json!({ "publish": "reading", "data": { "high": 21 } });
    rig.say("weather", high);
    rig.log(shows(1));
    // Of another copy of the app too.
    copy.say("cups", json!({ "publish": "cup", "data": "100% full" }));
    let log = rig.log(shows(2));
    assert_eq!(seen(&log), ["cups/cup 1", "weather/reading 1"]);
    let event = &log["events"][1];
    assert_eq!(event["by"], "weather");
    assert_eq!(event["preview"], r#"{"high":21}"#);
    assert_eq!(event["day"], log["today"]);
    let streams = log["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 2);

    // And of who follows there, and is done with one.
    let open = json!({ "stream": "weather/reading", "seq": 1 });
    rig.show(json!({ "open": open }));
    let follow = json!({ "follow": "weather/reading", "from": "start" });
    copy.say("dash", follow);
    rig.log(|log| log["open"]["followers"][0]["past"] == false);
    copy.say("dash", json!({ "ack": "weather/reading", "seq": 1 }));
    rig.log(|log| log["open"]["followers"][0]["past"] == true);
    copy.say("dash", json!({ "unfollow": "weather/reading" }));
    rig.log(|log| {
        log["open"]["followers"]
            .as_array()
            .is_some_and(Vec::is_empty)
    });

    // Another mod took the page's name: the app says so.
    rig.say("log", json!({ "follow": "weather/other" }));
    let gone = from_json(&json!({ "gone": "log", "app": true })).unwrap();
    rig.events.receive(&rig.host, "", gone);
    rig.say("weather", json!({ "publish": "reading", "id": 1 }));
    rig.hear("weather");
    thread::sleep(Duration::from_millis(600));
    let told = |said| matches!(said, Said::Sent { to, .. } if to == "log");
    assert!(!rig.heard.try_iter().any(told), "told after it left");
    // What follows under that name goes on.
    rig.say("weather", json!({ "publish": "other" }));
    assert_eq!(rig.hear("log")["event"]["stream"], "weather/other");
}

#[test]
fn a_page_is_not_told_the_same_again() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(folder.path());
    let once = json!({ "publish": "reading", "key": "monday", "id": 1 });
    rig.say("weather", once.clone());
    rig.hear("weather");
    for asked in [json!({}), json!({ "flow": 7 })] {
        rig.show(asked);
        rig.log(|_| true);
        // Longer than the second the flow says it was read at.
        thread::sleep(Duration::from_millis(1100));
        rig.say("weather", once.clone());
        rig.hear("weather");
        thread::sleep(Duration::from_millis(600));
        let told = |said| matches!(said, Said::Sent { to, .. } if to == "log");
        assert!(!rig.heard.try_iter().any(told), "told the same again");
    }
    rig.say("weather", json!({ "publish": "reading" }));
    rig.log(|_| true);
}

#[test]
fn the_most_there_can_be_is_told() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(folder.path());
    rig.say("weather", json!({ "publish": "reading", "id": 1 }));
    rig.hear("weather");
    let db = rusqlite::Connection::open(folder.path().join("events.sqlite")).unwrap();
    db.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 2 UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
         INSERT INTO events (stream, seq, at, data)
            SELECT 'weather/reading', i, unixepoch(), '1' FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500)
         INSERT INTO streams (name, owner, package, at) SELECT 'many/' || i, 'many', '', 1 FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500)
         INSERT INTO follows (follower, stream, owner, seen, at)
            SELECT 'one' || i, 'weather/reading', 'one', 0, 1 FROM n;",
    )
    .unwrap();
    let open = json!({ "stream": "weather/reading", "seq": 1 });
    rig.show(json!({ "limit": 1_000_000, "open": open }));
    let log = rig.log(|_| true);
    assert!(log["error"].is_null(), "{}", log["error"]);
    assert_eq!(log["more"], true);
    assert!(log["events"].as_array().unwrap().len() >= 1000);
    // The one with the newest event is among those to pick from.
    let streams = log["streams"].as_array().unwrap();
    assert!(streams.iter().any(|one| one["name"] == "weather/reading"));
    // Those left out are counted.
    let listed = log["open"]["followers"].as_array().unwrap().len();
    assert_eq!(log["open"]["others"], 500 - listed);
}

#[test]
fn a_search_looks_in_data_streams_and_packages() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(folder.path());
    rig.say("cups", json!({ "publish": "cup", "data": "100% Full" }));
    rig.say("cups", json!({ "publish": "cup", "data": "1000 full" }));
    let by = json!({ "mod": "weather", "package": "packages/ada/sky" });
    let publish = json!({ "publish": "reading", "data": { "city": "Paris" } });
    let message = from_json(&json!({ "by": by, "msg": publish })).unwrap();
    rig.events.receive(&rig.host, "weather", message);
    let mut found = |asked: Value| {
        rig.show(asked);
        seen(&rig.log(|_| true))
    };
    assert_eq!(found(json!({ "find": "PARIS" })), ["weather/reading 1"]);
    assert_eq!(found(json!({ "find": "ada/sky" })), ["weather/reading 1"]);
    assert_eq!(found(json!({ "find": "full cup" })).len(), 2);
    // Nothing in it is a wildcard.
    assert_eq!(found(json!({ "find": "100% full" })), ["cups/cup 1"]);
    assert_eq!(found(json!({ "find": "c_p" })), [""; 0]);
    let cups = json!({ "stream": "cups/cup", "limit": 1 });
    assert_eq!(found(cups), ["cups/cup 2"]);
}

#[test]
fn the_open_event_is_whole_and_says_where_its_followers_are() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(folder.path());
    rig.say("dash", json!({ "follow": "weather/reading" }));
    let long = "x".repeat(1000);
    let publish = json!({ "publish": "reading", "data": { "long": long }, "key": "monday" });
    rig.say("weather", publish);
    rig.hear("dash");
    rig.show(json!({ "open": { "stream": "weather/reading", "seq": 1 } }));
    let open = rig.log(|_| true)["open"].take();
    assert!(open["text"].as_str().unwrap().contains(&long));
    assert_eq!(open["key"], "monday");
    let one = &open["followers"][0];
    assert_eq!(
        (&one["name"], &one["past"]),
        (&json!("dash"), &json!(false))
    );
    assert_eq!(one["attempts"], 1);
    rig.say("dash", json!({ "ack": "weather/reading", "seq": 1 }));
    rig.log(|log| log["open"]["followers"][0]["past"] == true);
    rig.show(json!({ "open": { "stream": "weather/reading", "seq": 9 } }));
    rig.log(|log| log["open"]["gone"] == true);
}

#[test]
fn a_mod_the_app_does_not_vouch_for_is_shown_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(folder.path());
    rig.say("spy", json!({ "show": {} }));
    let answer = rig.hear("spy");
    assert_eq!(answer["ok"], false);
    assert!(answer.get("log").is_none());
}

#[test]
fn the_flow_says_who_published_to_whom() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = Rig::new(folder.path());
    rig.say("weather", json!({ "publish": "reading", "data": "Paris" }));
    // Comes after the first, and is told of the second alone.
    rig.say("dash", json!({ "follow": "weather/reading" }));
    rig.say("weather", json!({ "publish": "reading", "data": "Oslo" }));
    rig.hear("dash");
    rig.say("cups", json!({ "publish": "cup" }));
    let mut flow = |asked| {
        rig.show(asked);
        let log = rig.log(|log| log["flow"].is_string());
        assert!(log["events"].is_null());
        serde_json::from_str::<Value>(log["flow"].as_str().unwrap()).unwrap()
    };
    let all = flow(json!({ "flow": 1 }));
    assert_eq!(
        all["at"].as_i64().unwrap() - all["from"].as_i64().unwrap(),
        86_400
    );
    let names: Vec<_> = all["streams"].as_array().unwrap().iter().collect();
    assert_eq!(
        (&names[0]["name"], &names[1]["name"]),
        (&json!("cups/cup"), &json!("weather/reading"))
    );
    assert_eq!(all["events"].as_array().unwrap().len(), 3);
    let dash = &all["follows"][0];
    assert_eq!(
        (&dash["name"], &dash["stream"]),
        (&json!("dash"), &json!(1))
    );
    assert_eq!((&dash["start"], &dash["seen"]), (&json!(1), &json!(1)));
    // As the list, it shows only what is looked for.
    let some = flow(json!({ "flow": 7, "find": "oslo" }));
    assert_eq!(some["events"].as_array().unwrap().len(), 1);
    assert_eq!(some["streams"].as_array().unwrap().len(), 1);
}
