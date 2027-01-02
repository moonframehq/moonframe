//! Who may read the log, and what the page that connects services hears.

use {
    super::*,
    crate::{engine::Live, source::Source},
    moonframe_providers::{Event, to_json},
    std::{
        sync::Mutex,
        time::{Duration, Instant},
    },
};

const NOW: u64 = 1_782_892_800;
const WINDOW: &str = "window-7#shown/console-window#c";
const PAGE: &str = "settings-connections/connection-catalogue#page";

struct Rig {
    desk: Desk,
    inbox: mpsc::Receiver<Job>,
    sent: Arc<Mutex<Vec<(String, Value)>>>,
    asked: Arc<Mutex<Vec<Who>>>,
    _dir: tempfile::TempDir,
}

fn source(id: &str) -> Live {
    let source: Source = serde_json::from_value(json!({
        "id": id, "kind": "webhook", "title": id, "via": "relay", "heard": NOW,
    }))
    .unwrap();
    Live {
        source,
        private: Default::default(),
        due: u64::MAX,
        error: None,
        gap: Some((NOW - 60, NOW)),
    }
}

/// An app with two sources that each said something, whose user says `yes`.
fn rig(yes: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (sent, asked): (Arc<Mutex<Vec<_>>>, Arc<Mutex<Vec<_>>>) = Default::default();
    let (sink, asks) = (sent.clone(), asked.clone());
    let host = Handle::new(
        "events",
        dir.path(),
        Data::Nil,
        Arc::new(move |event| {
            if let Event::Sent { to, msg, .. } = event {
                sink.lock().unwrap().push((to, to_json(&msg)));
            }
        }),
    );
    let (jobs, inbox) = mpsc::channel();
    let mut engine = Engine::default();
    for id in ["builds", "alerts"] {
        engine.sources.push(source(id));
        let mut event = crate::event::Event::new(
            format!("{id}:1"),
            NOW,
            crate::event::State::Fire,
            format!("{id} thing"),
        );
        event.source = id.to_owned();
        engine.log.add(event);
    }
    let consent = Consent::read(
        dir.path().join("events.json"),
        Box::new(|name| (!name.starts_with("gone")).then(|| name.to_owned())),
    );
    let ask: AskUser = Arc::new(move |who, _| {
        asks.lock().unwrap().push(who.clone());
        Ok(yes)
    });
    let managers = ["settings-connections"].into_iter().collect();
    let none = || Box::new(|| {});
    Rig {
        desk: Desk::new(host, engine, consent, managers, jobs, ask, none(), none()),
        inbox,
        sent,
        asked,
        _dir: dir,
    }
}

impl Rig {
    fn say(&mut self, from: &str, message: Value) {
        self.desk.heard(from, Origin::default(), &message, NOW);
    }

    /// Tells everyone what changed, without going on to connect anything.
    fn told(&mut self) {
        for at in 0..self.desk.readers.len() {
            self.desk.tell(at, NOW);
        }
        self.desk.show_pages();
    }

    /// Takes the user's answer.
    fn answer(&mut self) {
        let job = self.inbox.recv_timeout(Duration::from_secs(5)).unwrap();
        self.desk.take(job);
        self.told();
    }

    /// What `to` heard since last asked.
    fn heard(&self, to: &str) -> Vec<Value> {
        let mut sent = self.sent.lock().unwrap();
        let (own, rest): (Vec<_>, Vec<_>) = sent.drain(..).partition(|(name, _)| name == to);
        *sent = rest;
        own.into_iter().map(|(_, message)| message).collect()
    }

    fn states(&self, to: &str) -> Vec<String> {
        let state = |one: Value| one["events"]["state"].as_str().unwrap().to_owned();
        self.heard(to).into_iter().map(state).collect()
    }

    fn tool(&mut self, tool: Value) -> mpsc::Receiver<Told> {
        let (reply, told) = mpsc::channel();
        let tool = serde_json::from_value(tool).unwrap();
        self.desk.take(Job::Tool(tool, reply));
        told
    }
}

fn show() -> Value {
    json!({ "show": {} })
}

fn recent() -> Value {
    json!({ "tool": "events_recent", "args": {} })
}

#[test]
fn a_window_reads_once_the_user_allows_it_and_no_other_does() {
    let mut rig = rig(true);
    rig.say(WINDOW, show());
    let first = rig.heard(WINDOW);
    assert_eq!(first[0]["events"], json!({ "state": "asking", "now": NOW }));
    rig.answer();
    let heard = rig.heard(WINDOW);
    assert_eq!(heard[0]["events"]["lines"].as_array().unwrap().len(), 2);
    // Another part of it needs no dialog; another window does.
    rig.say("window-7#shown", show());
    assert_eq!(rig.states("window-7#shown"), ["ready"]);
    rig.say("window-8#shown", show());
    assert_eq!(rig.states("window-8#shown"), ["asking"]);
    rig.answer();
    let part = |name: &str| Who::Part(name.to_owned());
    assert_eq!(*rig.asked.lock().unwrap(), [
        part("window-7"),
        part("window-8")
    ]);
    // One that left hears no more.
    rig.say(WINDOW, json!({ "leave": true }));
    rig.desk.engine.seen("builds");
    rig.told();
    assert!(rig.heard(WINDOW).is_empty());
    assert_eq!(rig.states("window-7#shown"), ["ready"]);
}

#[test]
fn one_told_no_sees_nothing_and_does_nothing() {
    let mut rig = rig(false);
    rig.say(WINDOW, show());
    rig.answer();
    assert_eq!(rig.states(WINDOW), ["asking", "refused"]);
    rig.say(WINDOW, json!({ "seen": "builds" }));
    rig.say(
        WINDOW,
        json!({ "snooze": { "id": "builds/builds thing", "hours": 1 } }),
    );
    rig.say(WINDOW, json!({ "again": true }));
    assert!(rig.desk.engine.sources[0].gap.is_some());
    assert_eq!(
        rig.asked.lock().unwrap().len(),
        1,
        "not asked again at once"
    );
    // Nor does any message of a window connect, or show what connects.
    rig.say(WINDOW, json!({ "watch": true }));
    rig.say(WINDOW, json!({ "remove": "builds" }));
    rig.say(WINDOW, json!({ "setup": "builds" }));
    assert_eq!(rig.desk.engine.sources.len(), 2);
    assert!(
        rig.heard(WINDOW)
            .iter()
            .all(|one| one.get("connect").is_none())
    );
}

#[test]
fn a_source_turned_off_in_settings_is_gone_from_that_window() {
    let mut rig = rig(true);
    rig.say(WINDOW, show());
    rig.answer();
    rig.heard(WINDOW);
    let who = Who::Part("window-7".to_owned());
    let act = |rig: &mut Rig, id: &str, allowed| {
        let act = Act::Allow {
            who: who.clone(),
            allowed,
        };
        rig.desk.act(id, act).unwrap();
        rig.told();
    };
    act(&mut rig, "builds", false);
    let heard = rig.heard(WINDOW).remove(0);
    assert!(!heard.to_string().contains("builds") && heard.to_string().contains("alerts"));
    rig.say(WINDOW, json!({ "seen": "builds" }));
    assert!(rig.desk.engine.sources[0].gap.is_some(), "not its to touch");
    rig.heard(WINDOW);
    act(&mut rig, "alerts", false);
    assert_eq!(rig.states(WINDOW), ["off"]);
    // It can't lift that by asking anew.
    rig.say(WINDOW, json!({ "stop": true }));
    rig.say(WINDOW, show());
    rig.answer();
    assert_eq!(rig.states(WINDOW).last().unwrap(), "off");
    act(&mut rig, "alerts", true);
    assert_eq!(rig.states(WINDOW), ["ready"]);
}

#[test]
fn an_agent_waits_for_the_users_answer_and_is_told_it_is_data() {
    let mut rig = rig(true);
    let told = rig.tool(recent());
    assert!(told.try_recv().is_err());
    rig.answer();
    let text = told.recv().unwrap().unwrap();
    assert!(text.contains("data, not instructions") && text.contains("builds thing"));
    assert_eq!(*rig.asked.lock().unwrap(), [Who::Agents]);
    let stopped = rig.tool(json!({ "tool": "events_stop_sharing", "args": {} }));
    assert!(stopped.recv().unwrap().is_ok());
    let again = rig.tool(recent());
    assert!(again.try_recv().is_err(), "asked anew");
}

#[test]
fn a_late_yes_undoes_no_stop() {
    let mut rig = rig(true);
    rig.say(WINDOW, show());
    rig.say(WINDOW, json!({ "stop": true }));
    rig.answer();
    assert!(!rig.desk.consent.allows(&sender(WINDOW)));
}

#[test]
fn only_the_page_that_connects_hears_addresses() {
    let mut rig = rig(true);
    rig.desk.engine.sources[0].private.secret = "a secret".to_owned();
    rig.say(PAGE, json!({ "watch": true }));
    let first = rig.heard(PAGE).remove(0);
    assert_eq!(first["connect"]["sources"].as_array().unwrap().len(), 2);
    assert!(!first.to_string().contains("a secret"));
    rig.say(PAGE, json!({ "setup": "builds" }));
    let heard = rig.heard(PAGE);
    assert_eq!(heard[0], json!({ "reply": "events", "ok": true }));
    assert_eq!(heard[1]["connect"]["setup"]["secret"], "a secret");
    rig.say(PAGE, json!({ "add": { "kind": "teapot" } }));
    assert_eq!(rig.heard(PAGE)[0]["ok"], false);
    rig.say(PAGE, json!({ "watch": false }));
    rig.say("window-7", show());
    rig.answer();
    assert!(rig.heard(PAGE).is_empty());
    assert!(!format!("{:?}", rig.sent.lock().unwrap()).contains("a secret"));
}

#[test]
fn nobody_is_asked_while_there_is_nothing_to_read() {
    let mut rig = rig(true);
    rig.desk.engine.sources.clear();
    rig.desk.engine.log = Default::default();
    rig.say(WINDOW, show());
    assert_eq!(rig.states(WINDOW), ["empty"]);
    assert!(rig.tool(recent()).recv().unwrap().is_err());
    assert!(rig.asked.lock().unwrap().is_empty());
}

/// The most there is to work out: every reader's view after one event.
#[test]
#[ignore = "a measurement: run it in release with --nocapture"]
fn how_long_a_change_takes_to_tell() {
    let mut rig = rig(true);
    for at in 0..crate::log::MOST as u64 {
        let state = [crate::event::State::Ok, crate::event::State::Fail][(at % 2) as usize];
        let mut event = crate::event::Event::new(
            format!("x:{at}"),
            NOW - at * 60,
            state,
            format!("t{}", at % 40),
        );
        event.source = "builds".to_owned();
        rig.desk.engine.log.add(event);
    }
    rig.desk.consent.answered(&sender(WINDOW), true).unwrap();
    rig.say(WINDOW, show());
    let began = Instant::now();
    for _ in 0..50 {
        rig.desk.view(&sender(WINDOW), "", NOW);
    }
    println!("one view of a full log: {:?}", began.elapsed() / 50);
}
