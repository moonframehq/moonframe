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

    /// The next message for `to`.
    fn hear(&self, to: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if let Said::Sent { to: at, msg, .. } = self.heard.recv_timeout(left).unwrap()
                && at == to
            {
                let msg = to_json(&msg);
                // An event says whose it is, for the app alone.
                let event = msg.get("package").and(msg.get("msg"));
                return event.cloned().unwrap_or(msg);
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
