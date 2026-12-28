#![allow(clippy::unwrap_used)]

use {
    super::*,
    crate::store::{MAX_ATTEMPTS, MAX_FOLLOWS},
    std::path::Path,
};

const NOW: i64 = 1_800_000_000;

fn window(id: u64) -> Origin {
    Some(id).into()
}

fn engine(folder: &Path) -> Engine {
    engine_with(folder, Packages::new(None))
}

fn engine_with(folder: &Path, packages: Packages) -> Engine {
    let store = Store::open(&folder.join("events.sqlite"), NOW).unwrap();
    Engine::new(store, packages, Vec::new())
}

/// What `from` is answered, in window 1.
fn ask(engine: &mut Engine, from: &str, message: Value, now: i64) -> Value {
    let out = engine.heard(from, window(1), &message, now);
    out.map_or(Value::Null, |out| {
        assert_eq!(out.to, from);
        out.message
    })
}

/// The events told at `now`: to whom, which and the attempt.
fn told(engine: &mut Engine, now: i64) -> Vec<(String, i64, i64)> {
    engine
        .due(now)
        .0
        .into_iter()
        .filter_map(|out| {
            let event = &out.message["event"];
            Some((out.to, event["seq"].as_i64()?, event["attempt"].as_i64()?))
        })
        .collect()
}

fn one(to: &str, seq: i64, attempt: i64) -> Vec<(String, i64, i64)> {
    vec![(to.to_owned(), seq, attempt)]
}

#[test]
fn an_event_reaches_its_follower_and_the_next_waits_for_it() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    let answer = ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading", "id": 1 }),
        NOW,
    );
    assert_eq!(
        answer,
        json!({ "events": "follow", "id": 1, "ok": true, "stream": "weather/reading", "seq": 0, "aside": 0 })
    );
    for high in [21, 22] {
        let answer = ask(
            &mut engine,
            "weather",
            json!({ "publish": "reading", "data": { "high": high }, "by": "dash", "id": "p" }),
            NOW,
        );
        assert_eq!(answer["ok"], true);
    }
    let (news, _) = engine.due(NOW);
    assert_eq!(news, [Out {
        origin: window(1),
        to: "dash".to_owned(),
        message: json!({ "event": {
            "stream": "weather/reading", "seq": 1, "by": "weather", "at": NOW,
            "data": { "high": 21 }, "attempt": 1,
        } }),
    }]);
    assert_eq!(told(&mut engine, NOW + 1), []);
    // Without an id a request that went well is not answered.
    let ack = json!({ "ack": "weather/reading", "seq": 1 });
    assert_eq!(ask(&mut engine, "dash", ack, NOW + 1), Value::Null);
    assert_eq!(told(&mut engine, NOW + 1), one("dash", 2, 1));
    ask(
        &mut engine,
        "dash",
        json!({ "ack": "weather/reading", "seq": 2 }),
        NOW + 1,
    );
    // With nothing to tell it sleeps until a message comes.
    assert_eq!(engine.due(NOW + 1), (Vec::new(), None));
}

#[test]
fn a_restart_between_publish_and_ack_tells_it_again_at_once() {
    let folder = tempfile::tempdir().unwrap();
    {
        let mut engine = engine(folder.path());
        ask(
            &mut engine,
            "dash",
            json!({ "follow": "weather/reading" }),
            NOW,
        );
        ask(&mut engine, "weather", json!({ "publish": "reading" }), NOW);
        assert_eq!(told(&mut engine, NOW), one("dash", 1, 1));
    }
    let mut engine = engine(folder.path());
    // Not before its follower is back.
    assert_eq!(engine.due(NOW + 1), (Vec::new(), None));
    ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading", "from": "now" }),
        NOW + 1,
    );
    assert_eq!(told(&mut engine, NOW + 1), one("dash", 1, 2));
}

#[test]
fn one_not_acknowledged_comes_later_each_time_then_is_set_aside() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading" }),
        NOW,
    );
    for _ in 0..2 {
        ask(&mut engine, "weather", json!({ "publish": "reading" }), NOW);
    }
    let (mut now, mut waits) = (NOW, Vec::new());
    for attempt in 1..=MAX_ATTEMPTS {
        assert_eq!(told(&mut engine, now), one("dash", 1, attempt));
        let next = engine.due(now).1.unwrap();
        assert_eq!(told(&mut engine, next - 1), []);
        waits.push(next - now);
        now = next;
    }
    assert_eq!(waits, [30, 60, 120, 240, 480, 960, 1920, 3600]);
    let (news, _) = engine.due(now);
    let said: Vec<&Value> = news.iter().map(|out| &out.message).collect();
    assert_eq!(
        said[0],
        &json!({ "events": "aside", "stream": "weather/reading", "seq": 1, "aside": 1 })
    );
    let event = &said[1]["event"];
    assert_eq!(
        (&event["seq"], &event["attempt"], &event["aside"]),
        (&json!(2), &json!(1), &json!(1))
    );
    let answer = ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading", "id": 1 }),
        now,
    );
    assert_eq!(answer["aside"], 1);
}

#[test]
fn following_each_time_it_is_told_does_not_loop() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading" }),
        NOW,
    );
    ask(&mut engine, "weather", json!({ "publish": "reading" }), NOW);
    assert_eq!(told(&mut engine, NOW), one("dash", 1, 1));
    ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading" }),
        NOW,
    );
    assert_eq!(told(&mut engine, NOW), []);
}

#[test]
fn followers_keep_places_of_their_own() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    let publish = json!({ "publish": "reading" });
    ask(&mut engine, "weather", publish.clone(), NOW);
    ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading", "from": "start" }),
        NOW,
    );
    ask(
        &mut engine,
        "log",
        json!({ "follow": "weather/reading" }),
        NOW,
    );
    ask(&mut engine, "weather", publish.clone(), NOW);
    let mut both = told(&mut engine, NOW);
    both.sort();
    assert_eq!(both, [("dash".to_owned(), 1, 1), ("log".to_owned(), 2, 1)]);
    ask(
        &mut engine,
        "dash",
        json!({ "ack": "weather/reading", "seq": 1 }),
        NOW,
    );
    assert_eq!(told(&mut engine, NOW), one("dash", 2, 1));
    // One that stops loses its place, the other does not.
    ask(
        &mut engine,
        "log",
        json!({ "unfollow": "weather/reading" }),
        NOW,
    );
    ask(
        &mut engine,
        "log",
        json!({ "follow": "weather/reading" }),
        NOW,
    );
    assert_eq!(told(&mut engine, NOW), []);
    ask(&mut engine, "weather", publish, NOW);
    assert_eq!(told(&mut engine, NOW), one("log", 3, 1));
}

#[test]
fn only_the_owner_publishes() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    // The name of another's stream, however it is written.
    for name in ["weather/reading", "../weather/reading", "", "a b", "é"] {
        let answer = ask(&mut engine, "evil", json!({ "publish": name }), NOW);
        assert_eq!(answer["ok"], false, "{name}");
    }
    for (from, by) in [
        ("weather", Some("weather")),
        // What it draws speaks for it.
        ("weather/number-field#high", Some("weather")),
        // A copy any mod may mount does not, nor what that draws.
        ("weather#2", None),
        ("weather#2/number-field#high", None),
        // A window an agent wrote is mounted by the shell only; another mod's
        // mount of it is that mod's.
        ("window-3#shown", Some("window-3")),
        ("window-3#shown/list#a", Some("window-3")),
        ("evil/window-3#shown", Some("evil")),
        ("scratch:weather", None),
        ("scratch:weather/list#a", None),
        // An entry a host added has a name of its own.
        ("acme:weather", Some("acme:weather")),
    ] {
        let name = from.replace(['#', '/', ':'], "-");
        let message = json!({ "publish": name, "by": "weather", "stream": "weather/x", "id": 1 });
        let answer = ask(&mut engine, from, message, NOW);
        assert_eq!(answer["ok"], by.is_some(), "{from}: {answer}");
        if let Some(by) = by {
            let event = engine
                .store
                .latest(&format!("{by}/{name}"))
                .unwrap()
                .unwrap();
            assert_eq!(event.by, by);
        }
    }
    let names = engine.store.streams().unwrap();
    assert!(!names.contains_key("weather/x"));
}

#[test]
fn copies_of_a_mod_follow_apart() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    for from in ["dash#a", "dash#b"] {
        ask(
            &mut engine,
            from,
            json!({ "follow": "weather/reading" }),
            NOW,
        );
    }
    ask(&mut engine, "weather", json!({ "publish": "reading" }), NOW);
    assert_eq!(told(&mut engine, NOW).len(), 2);
    ask(
        &mut engine,
        "dash#a",
        json!({ "ack": "weather/reading", "seq": 1 }),
        NOW,
    );
    assert_eq!(told(&mut engine, NOW + 30), one("dash#b", 1, 2));
}

#[test]
fn one_window_is_told_and_another_takes_over() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    let follow = json!({ "follow": "weather/reading" });
    let closed = json!({ "closed": true });
    for id in [1, 2] {
        engine.heard("dash", window(id), &follow, NOW);
    }
    ask(&mut engine, "weather", json!({ "publish": "reading" }), NOW);
    let to = |engine: &mut Engine, now| -> Vec<(Origin, i64)> {
        (engine.due(now).0.iter())
            .map(|out| {
                (
                    out.origin,
                    out.message["event"]["attempt"].as_i64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(to(&mut engine, NOW), [(window(1), 1)]);
    // It does not answer there: the other one is asked.
    assert_eq!(to(&mut engine, NOW + 30), [(window(2), 2)]);
    // That one closes with it: at once, and it was no attempt.
    engine.heard("", window(2), &closed, NOW + 31);
    assert_eq!(to(&mut engine, NOW + 31), [(window(1), 2)]);
    // With no window left nothing is told, and nothing counts.
    engine.heard("", window(1), &closed, NOW + 32);
    assert_eq!(engine.due(NOW + 9999), (Vec::new(), None));
    engine.heard("dash", window(3), &follow, NOW + 9999);
    assert_eq!(to(&mut engine, NOW + 9999), [(window(3), 2)]);
}

#[test]
fn a_mod_turned_off_uses_up_no_attempts() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading" }),
        NOW,
    );
    ask(&mut engine, "weather", json!({ "publish": "reading" }), NOW);
    assert_eq!(told(&mut engine, NOW), one("dash", 1, 1));
    // Only the app says so.
    let gone = json!({ "gone": "dash" });
    assert_eq!(ask(&mut engine, "evil", gone.clone(), NOW)["ok"], false);
    engine.heard("", window(1), &gone, NOW);
    assert_eq!(engine.due(NOW + 9999), (Vec::new(), None));
    ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading" }),
        NOW + 9999,
    );
    assert_eq!(told(&mut engine, NOW + 9999), one("dash", 1, 1));
}

#[test]
fn what_is_too_much_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    let mut deep = json!(1);
    for _ in 0..15 {
        deep = json!([deep]);
    }
    for message in [
        json!({ "publish": "reading", "data": "x".repeat(MAX_DATA) }),
        json!({ "publish": "reading", "data": deep }),
        json!({ "publish": "reading", "key": 7 }),
        json!({ "publish": "reading", "key": "k".repeat(MAX_KEY + 1) }),
        json!({ "publish": "r".repeat(MAX_NAME + 1) }),
        json!({ "follow": "weather" }),
        json!({ "follow": "weather/a/b" }),
        json!({ "follow": "weather/reading", "from": "then" }),
        json!({ "ack": "weather/reading" }),
        json!({ "nothing": true }),
    ] {
        let answer = ask(&mut engine, "weather", message.clone(), NOW);
        assert_eq!(answer["ok"], false, "{message}");
        assert!(answer["error"].is_string());
    }
    assert!(engine.store.streams().unwrap().is_empty());
    for n in 0..MAX_FOLLOWS {
        let follow = json!({ "follow": format!("weather/{n}") });
        assert_eq!(
            ask(&mut engine, &format!("dash#{n}"), follow, NOW),
            Value::Null
        );
    }
    let answer = ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/more" }),
        NOW,
    );
    assert_eq!(answer["ok"], false);
}

#[test]
fn a_mod_publishes_so_much_at_once() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    let publish = json!({ "publish": "reading" });
    for _ in 0..BURST {
        assert_eq!(
            ask(&mut engine, "weather", publish.clone(), NOW),
            Value::Null
        );
    }
    assert_eq!(
        ask(&mut engine, "weather", publish.clone(), NOW)["ok"],
        false
    );
    // It is the only one held back, and not for long.
    assert_eq!(ask(&mut engine, "notes", publish.clone(), NOW), Value::Null);
    for _ in 0..PER_SECOND {
        assert_eq!(
            ask(&mut engine, "weather", publish.clone(), NOW + 1),
            Value::Null
        );
    }
    assert_eq!(ask(&mut engine, "weather", publish, NOW + 1)["ok"], false);
}

/// Writes the mod `weather` in `folder`.
fn put(folder: &Path) {
    let folder = folder.join("mods/weather");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("main.luau"), "").unwrap();
}

/// Installs the plugin `id`, which brings the mod `weather`, alone.
fn install(own: &Path, id: &str) {
    put(&own.join("packages").join(id));
    let list = format!("[package.\"{id}\"]\nurl = \"https://{id}\"\n");
    std::fs::write(own.join("packages.toml"), list).unwrap();
}

#[test]
fn a_plugin_that_takes_the_name_of_a_removed_one_starts_anew() {
    let folder = tempfile::tempdir().unwrap();
    let own = folder.path().join("own");
    install(&own, "github.com/ana/weather");
    let mut engine = engine_with(folder.path(), Packages::new(Some(own.clone())));
    let publish = json!({ "publish": "reading", "key": "mon", "data": "ana", "id": 1 });
    assert_eq!(ask(&mut engine, "weather", publish.clone(), NOW)["seq"], 1);
    assert_eq!(
        ask(&mut engine, "weather", publish.clone(), NOW)["again"],
        true
    );
    // While the app runs: no restart is needed.
    install(&own, "github.com/bolette/weather");
    let answer = ask(&mut engine, "weather", publish.clone(), NOW);
    assert_eq!(
        (&answer["seq"], &answer["again"]),
        (&json!(2), &Value::Null)
    );
    // Removed, or off, its streams are kept and no longer offered.
    let offered = |engine: &Engine| {
        crate::present(&engine.store, &mut Packages::new(Some(own.clone()))).unwrap()
    };
    let from = |package: &str| BTreeMap::from([("weather/reading".into(), package.into())]);
    assert_eq!(
        offered(&engine),
        from("packages/github.com/bolette/weather")
    );
    std::fs::write(own.join("packages.toml"), "").unwrap();
    assert!(offered(&engine).is_empty());
    install(&own, "github.com/bolette/weather");
    assert!(!offered(&engine).is_empty());
    // The user's own copy of a mod goes on where the plugin was.
    put(&own);
    assert_eq!(ask(&mut engine, "weather", publish, NOW)["again"], true);
    // What is there is still the plugin's, until that copy adds to it.
    assert_eq!(
        offered(&engine),
        from("packages/github.com/bolette/weather")
    );
    let more = json!({ "publish": "reading", "data": "mine" });
    ask(&mut engine, "weather", more.clone(), NOW);
    assert_eq!(offered(&engine), from(""));
    std::fs::remove_dir_all(own.join("mods")).unwrap();
    assert_eq!(offered(&engine), from(""));
    ask(&mut engine, "weather", more, NOW);
    assert_eq!(
        offered(&engine),
        from("packages/github.com/bolette/weather")
    );
}

/// A follower is told more than the data: what is on disk has to fit with it.
#[test]
fn what_is_published_can_be_told() {
    let folder = tempfile::tempdir().unwrap();
    let mut engine = engine(folder.path());
    ask(
        &mut engine,
        "dash",
        json!({ "follow": "weather/reading" }),
        NOW,
    );
    let publish = |engine: &mut Engine, many: usize| {
        let data = vec![1; many];
        let message = json!({ "publish": "reading", "data": data, "id": 1 });
        ask(engine, "weather", message, NOW)["ok"] == true
    };
    let most = moonframe_providers::MAX_ENTRIES;
    let fits = (most - 40..most).rfind(|many| publish(&mut engine, *many));
    assert!(fits.is_some_and(|fits| fits < most - 9), "{fits:?}");
    let mut now = NOW;
    let mut heard = 0;
    loop {
        let (news, _) = engine.due(now);
        let Some(out) = news.into_iter().next() else {
            break;
        };
        from_json(&out.message).unwrap();
        heard += 1;
        let seq = &out.message["event"]["seq"];
        ask(
            &mut engine,
            "dash",
            json!({ "ack": "weather/reading", "seq": seq }),
            now,
        );
        now += 1;
    }
    assert!(heard > 0);
}

/// A package that is one mod is named after its folder, as the app does it.
#[test]
fn a_package_of_one_mod_is_known_by_the_mod_s_name() {
    let folder = tempfile::tempdir().unwrap();
    let own = folder.path().join("own");
    let id = "github.com/ana/My.Weather";
    let package = own.join("packages").join(id);
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("main.luau"), "").unwrap();
    let list = format!("[package.\"{id}\"]\nurl = \"https://{id}\"\n");
    std::fs::write(own.join("packages.toml"), list).unwrap();
    let mut packages = Packages::new(Some(own));
    assert!(packages.changed());
    assert_eq!(packages.of("my-weather"), Some(format!("packages/{id}")));
    // The app runs nothing else of it: what is in `mods` is no mod.
    put(&package);
    assert_eq!(packages.of("weather"), None);
}

/// Linked packages may be in one another, and the user's folder in one.
#[test]
fn a_mod_is_of_the_deepest_package_that_holds_it() {
    let folder = tempfile::tempdir().unwrap();
    let outer = folder.path().join("a-root");
    let inner = outer.join("b-weather");
    let own = outer.join("own");
    put(&outer);
    put(&inner);
    std::fs::create_dir_all(&own).unwrap();
    // What `moonframe mod link` writes, the parent first.
    let entry =
        |id: &str, path: &Path| format!("[package.\"{id}\"]\nurl = {path:?}\nlink = true\n");
    let list = entry("a-root", &outer) + &entry("b-weather", &inner);
    std::fs::write(own.join("packages.toml"), list).unwrap();
    let mut packages = Packages::new(Some(own.clone()));
    assert!(packages.changed());
    let inner = inner.to_string_lossy().into_owned();
    assert_eq!(packages.of("weather"), Some(inner));
    put(&own);
    assert_eq!(packages.of("weather"), None);
}
