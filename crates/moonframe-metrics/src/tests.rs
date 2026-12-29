use {
    crate::{
        Heard, Looker, Metrics, Worker,
        chats::{self, Chat},
        logs::{Agent, Logs},
        memory::{Looks, Memory},
        page,
        store::{Error, Store},
    },
    moonframe_providers::{Event, Handle, Mods, Native as _, from_json, to_json},
    moonkit_tokens::Range,
    serde_json::{Value, json},
    std::{collections::HashSet, fs, path::Path, sync::mpsc, time::Duration},
};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// Tuesday, 1 December 2026, 15:30 UTC.
const NOW: i64 = 1_796_139_000_000;

fn store(dir: &Path) -> Store {
    Store::open(&dir.join("state/metrics.sqlite")).unwrap()
}

fn memory(agents: i64, app: i64) -> Memory {
    Memory {
        agents: agents * 1_000_000,
        app: app * 1_000_000,
        helpers: 0,
    }
}

fn written(dir: &Path, range: Range, store: &Store) -> Value {
    let at = |name: &str| dir.join(name);
    let mut logs = Logs::at(vec![(Agent::Claude, at("claude"))]);
    page::write(range, NOW, 0, &mut logs, store, &at("activity.sqlite")).unwrap()
}

fn stamp(at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at)
        .unwrap()
        .to_rfc3339()
}

/// A chat with a turn of `tokens` new ones and as many from the cache at each
/// of `times`.
fn claude(dir: &Path, session: &str, times: &[i64], tokens: i64) {
    let folder = dir.join("claude/-tmp");
    fs::create_dir_all(&folder).unwrap();
    let lines: String = times
        .iter()
        .map(|at| {
            let user =
                json!({ "type": "user", "timestamp": stamp(*at), "message": { "content": "Hi" } });
            let reply = json!({ "type": "assistant", "timestamp": stamp(at + 4_000), "message": {
                "id": format!("m{at}"), "model": "claude-opus-5-5", "stop_reason": "end_turn",
                "usage": { "input_tokens": tokens, "cache_read_input_tokens": tokens },
            } });
            format!("{user}\n{reply}\n")
        })
        .collect();
    fs::write(folder.join(format!("{session}.jsonl")), lines).unwrap();
}

fn chat(session: &str) -> Chat {
    Chat {
        agent: "claude".into(),
        session: session.into(),
        since: 0,
    }
}

#[test]
fn the_chats_on_this_computer_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("simple.json");
    assert_eq!(chats::read(&file, NOW), chats::Saved::default());
    let saved = json!({
        "chats": [
            { "agent": "claude", "session": "a", "created": 5, "pid": 7, "host": null },
            { "agent": "codex", "session": null, "created": 6, "pid": null },
            { "agent": "claude", "session": "far", "pid": 9, "host": "box" },
        ],
        "warm": { "pid": 8 },
    });
    fs::write(&file, saved.to_string()).unwrap();
    let found = chats::read(&file, NOW);
    assert_eq!(found.chats, [Chat {
        since: 5,
        ..chat("a")
    }]);
    assert_eq!(found.programs, HashSet::from([7, 8]));

    // Those no longer loaded are in the history, not all of them here or new.
    let history = rusqlite::Connection::open(dir.path().join("simple.sqlite")).unwrap();
    history
        .execute_batch(&format!(
            "CREATE TABLE chats (n INTEGER PRIMARY KEY, agent TEXT, session TEXT,
                created INTEGER, updated INTEGER, cwd TEXT);
             CREATE TABLE hosts (chat INTEGER PRIMARY KEY, id TEXT, name TEXT);
             INSERT INTO chats VALUES (1, 'claude', 'older', 6, {NOW}, '/work'),
                (2, 'claude', 'ancient', 1, 2, '/old'), (3, 'claude', 'far', 6, {NOW}, '/far'),
                (4, 'claude', NULL, 6, {NOW}, '/new');
             INSERT INTO hosts VALUES (3, 'box', 'Box');"
        ))
        .unwrap();
    let found = chats::read(&file, NOW);
    assert_eq!(found.chats, [
        Chat {
            since: 5,
            ..chat("a")
        },
        Chat {
            since: 6,
            ..chat("older")
        },
    ]);
    let folders = HashSet::from([("claude".to_owned(), "/work".into())]);
    assert_eq!(found.folders, folders);
}

#[test]
fn a_week_adds_up_by_day_and_against_the_one_before() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(dir.path());
    store.keep(NOW, None, &[chat("a"), chat("copy")]).unwrap();
    claude(
        dir.path(),
        "a",
        &[NOW - 8 * DAY, NOW - DAY, NOW - HOUR],
        100,
    );
    // One carried on from it has what it said again.
    claude(dir.path(), "copy", &[NOW - DAY], 100);
    let page = written(dir.path(), Range::Week, &store);
    let buckets = page["buckets"].as_array().unwrap();
    let days: Vec<_> = buckets
        .iter()
        .map(|b| b["label"].as_str().unwrap())
        .collect();
    assert_eq!(days, ["Wed", "Thu", "Fri", "Sat", "Sun", "Mon", "Tue"]);
    let new: Vec<_> = buckets
        .iter()
        .map(|b| b["tokens"][0].as_i64().unwrap())
        .collect();
    assert_eq!(new, [0, 0, 0, 0, 0, 100, 100]);
    let tokens = &page["tokens"];
    assert_eq!(
        (
            &tokens["new"],
            &tokens["cached"],
            &tokens["share"],
            &tokens["before"]
        ),
        (&json!(200), &json!(200), &json!(0.5), &json!(100))
    );
    assert!(tokens["cost"].as_f64().unwrap() > 0.0);
    assert_eq!(page["turns"]["median"], 4_000);
    assert_eq!(page["turns"]["count"], 2);
    assert_eq!(page["turns"]["before"], 1);
    // Claude Code may have deleted what a month is compared with.
    let month = written(dir.path(), Range::Month, &store);
    assert_eq!(month["tokens"]["new"], 300);
    assert_eq!(month["tokens"]["before"], Value::Null);
}

#[test]
fn memory_keeps_its_peak_and_shades_what_nobody_looked_at() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(dir.path());
    store
        .keep(NOW - 3 * HOUR, Some(&memory(400, 300)), &[])
        .unwrap();
    store
        .keep(NOW - 3 * HOUR + 300_000, Some(&memory(900, 300)), &[])
        .unwrap();
    store.keep(NOW, Some(&memory(0, 350)), &[]).unwrap();
    let memory = &written(dir.path(), Range::Day, &store)["memory"];
    assert_eq!(
        (&memory["now"], &memory["peak"]),
        (&json!(350), &json!(1200))
    );
    assert_eq!(memory["parts"]["app"], 350);
    assert_eq!(memory["at"], "12:35");
    let slots = memory["titles"].as_array().unwrap();
    for part in ["agents", "app", "helpers"] {
        assert_eq!(
            memory["points"][part].as_array().unwrap().len(),
            slots.len()
        );
    }
    let looked = slots.iter().position(|title| title == "12:30").unwrap();
    assert_eq!(memory["points"]["agents"][looked], 900);
    assert_eq!(slots[looked - 1], "12:00, not recorded yet");
    assert_eq!(slots[looked + 1], "13:00, not running");
    assert_eq!(
        memory["bands"],
        json!([{ "from": 1, "to": looked }, { "from": looked + 2, "to": slots.len() - 1 }])
    );
    for range in [Range::Week, Range::Month] {
        let memory = &written(dir.path(), range, &store)["memory"];
        assert_eq!(memory["peak"], 1200);
        assert!(!memory["labels"].as_array().unwrap().is_empty());
    }
}

#[test]
fn nothing_yet_is_no_error() {
    let dir = tempfile::tempdir().unwrap();
    let page = written(dir.path(), Range::Month, &store(dir.path()));
    assert_eq!(page["tokens"]["new"], 0);
    assert_eq!(page["tokens"]["share"], Value::Null);
    assert_eq!(page["memory"]["now"], Value::Null);
    assert_eq!(page["actions"], json!([]));
}

#[test]
fn what_is_too_old_goes_and_a_deleted_chat_stays() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(dir.path());
    let old = NOW - 100 * DAY;
    store
        .keep(old, Some(&memory(1, 1)), &[chat("old")])
        .unwrap();
    store
        .keep(NOW - DAY, Some(&memory(1, 1)), &[chat("gone")])
        .unwrap();
    store.keep(NOW, None, &[]).unwrap();
    assert_eq!(store.chats().unwrap(), [chat("gone")]);
    assert!(store.began().unwrap().unwrap() > old);
}

#[test]
fn a_newer_versions_store_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    drop(store(dir.path()));
    let path = dir.path().join("state/metrics.sqlite");
    let newer = rusqlite::Connection::open(&path).unwrap();
    newer.pragma_update(None, "user_version", 99).unwrap();
    assert!(matches!(Store::open(&path), Err(Error::Newer)));
}

#[test]
fn a_store_that_cannot_be_opened_is_told() {
    let dir = tempfile::tempdir().unwrap();
    // A folder is where the database should be.
    let mut metrics = crate::native(crate::Places {
        activity: dir.path().join("activity.sqlite"),
        store: dir.path().to_owned(),
    });
    let (shared, told) = mpsc::channel();
    let host = Handle::new(
        "metrics",
        dir.path(),
        from_json(&json!({})).unwrap(),
        std::sync::Arc::new(move |event| {
            if let Event::Published { data, .. } = event {
                let _ = shared.send(to_json(&data));
            }
        }),
    );
    metrics.start(&host).unwrap();
    let said = told.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(said["available"], false);
    assert!(said["error"].as_str().unwrap().contains("cannot be read"));
}

#[test]
fn a_closed_window_is_answered_no_more() {
    let dir = tempfile::tempdir().unwrap();
    let host = Handle::new(
        "metrics",
        dir.path(),
        from_json(&json!({})).unwrap(),
        std::sync::Arc::new(|_| {}),
    );
    let looker = |window: u64| Looker {
        origin: Some(window).into(),
        name: "metrics#shown".to_owned(),
        range: Range::Week,
    };
    let mut worker = Worker {
        host,
        chats: dir.path().join("simple.json"),
        activity: dir.path().join("activity.sqlite"),
        logs: Logs::at(Vec::new()),
        looks: Looks::new(),
        store: store(dir.path()),
        lookers: vec![looker(1), looker(2)],
    };
    // The app says so, from no mod, and a mod cannot.
    let (inbox, heard) = mpsc::channel();
    let mut metrics = Metrics {
        places: None,
        readers: Mods::default(),
        inbox: Some(inbox),
    };
    let closed = || from_json(&json!({ "closed": true })).unwrap();
    metrics.receive(&worker.host, "metrics#shown", closed());
    assert!(heard.try_recv().is_err());
    metrics.receive(&worker.host, "", closed());
    assert!(matches!(heard.try_recv(), Ok(Heard::Closed(_))));

    let (inbox, heard) = mpsc::channel();
    inbox.send(Heard::Closed(Some(1).into())).unwrap();
    drop(inbox);
    worker.serve(&heard);
    let left: Vec<_> = worker.lookers.iter().map(|looker| looker.origin).collect();
    assert!(left == [Some(2).into()]);
}

#[test]
fn only_the_page_is_answered_and_only_while_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    let (sent, told) = mpsc::channel();
    let settings = from_json(&json!({ "readers": ["metrics#shown"] })).unwrap();
    let host = Handle::new(
        "metrics",
        dir.path(),
        settings,
        std::sync::Arc::new(move |event| {
            if let Event::Sent { to, msg, .. } = event {
                let _ = sent.send((to, to_json(&msg)));
            }
        }),
    );
    let at = |name: &str| dir.path().join(name);
    let mut worker = Worker {
        host: host.clone(),
        chats: at("simple.json"),
        activity: at("activity.sqlite"),
        logs: Logs::at(vec![(Agent::Claude, at("claude"))]),
        looks: Looks::new(),
        store: store(dir.path()),
        lookers: Vec::new(),
    };
    let (inbox, heard) = mpsc::channel();
    let worker = std::thread::spawn(move || worker.serve(&heard));
    let mut metrics = Metrics {
        places: None,
        readers: Mods::from_settings(host.settings(), "readers"),
        inbox: Some(inbox),
    };
    let mut say = |from: &str, message: Value| {
        metrics.receive(&host, from, from_json(&message).unwrap());
    };
    let next = || told.recv_timeout(Duration::from_secs(20)).unwrap();

    for from in ["window-1", "metrics", "metrics#mine"] {
        say(from, json!({ "look": true }));
        let (to, said) = next();
        assert_eq!(to, from);
        assert!(said["metrics"]["error"].is_string() && said["metrics"]["tokens"].is_null());
    }
    // What the page draws asks for it, and the page is told.
    say(
        "metrics#shown/metrics-here#here",
        json!({ "look": true, "range": "24h" }),
    );
    let (to, said) = next();
    assert_eq!(
        (&*to, &said["metrics"]["range"]),
        ("metrics#shown", &json!("24h"))
    );
    assert!(said["metrics"]["memory"]["now"].as_i64().unwrap() > 0);
    say("metrics#shown/metrics-here#here", json!({ "look": false }));
    drop(metrics);
    worker.join().unwrap();
    assert!(told.try_recv().is_err());
}
