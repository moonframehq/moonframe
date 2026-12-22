//! Per-torrent options, share limits and the queue on Riptide's own engine,
//! through the provider as the app drives it, across a restart. Loopback
//! only: nothing leaves the machine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    crate::{
        Provider, actions,
        creator::{Job, Request},
        native::Native,
        qbit::Client,
    },
    serde_json::{Value, json},
    std::{env, fs, path::Path, thread, time::Duration},
};

fn start(folder: &Path) -> Provider {
    let mut provider = Provider {
        client: Some(Client::Native(Box::new(
            Native::start(folder, false).unwrap(),
        ))),
        ..Provider::default()
    };
    provider.refresh();
    assert!(provider.connected, "{:?}", provider.error);
    provider
}

/// A .torrent of a new file `name` under `folder`; its hash.
fn make(root: &Path, folder: &Path, name: &str, private: bool) -> (String, String) {
    let file = folder.join(name);
    fs::write(&file, vec![name.len() as u8; 200_000]).unwrap();
    let output = root.join(format!("{name}.torrent"));
    let job = Job::start(Request {
        source: file,
        output: output.clone(),
        trackers: "http://127.0.0.1:9/announce/0123456789abcdef0123456789abcdef".to_owned(),
        private,
        ..Request::default()
    });
    for _ in 0..300 {
        if job.progress().finished {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    (output.display().to_string(), job.progress().hash.unwrap())
}

fn add(provider: &mut Provider, file: &str, folder: &Path, seed: bool) {
    assert!(provider.act(&actions::Action::Add(actions::Add {
        files: vec![file.to_owned()],
        save_path: folder.display().to_string(),
        skip_check: seed,
        ..actions::Add::default()
    })));
}

/// Refresh (and act on share limits) until `done` holds of the torrents'
/// fields, for up to 10 s.
fn wait(provider: &mut Provider, what: &str, done: impl Fn(&Provider) -> bool) {
    for _ in 0..50 {
        provider.refresh();
        provider.enforce_share_limits();
        if done(provider) {
            return;
        }
        thread::sleep(Duration::from_millis(200));
    }
    panic!("never: {what}: {:?}", provider.data.torrents);
}

fn field(provider: &Provider, hash: &str, key: &str) -> Value {
    provider.data.torrents[hash][key].clone()
}

/// Send what a writer's control sends; the error it came to, if any.
fn send(provider: &mut Provider, message: Value) -> Option<String> {
    assert!(provider.configure(&message), "{message}");
    provider.action_error.clone()
}

#[test]
fn options_share_limits_and_the_queue_hold_on_the_native_engine() {
    if !moonframe_libtorrent::available() {
        eprintln!("no libtorrent in this build: skipped");
        return;
    }
    let root = env::temp_dir().join(format!("riptide-options-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (state, content, elsewhere, empty) = (
        root.join("state"),
        root.join("content"),
        root.join("elsewhere"),
        root.join("empty"),
    );
    for dir in [&state, &content, &elsewhere, &empty] {
        fs::create_dir_all(dir).unwrap();
    }
    let lo = if cfg!(target_os = "macos") {
        "lo0"
    } else {
        "lo"
    };
    fs::write(
        state.join("native.json"),
        json!({ "interface": lo, "listen_port": 0, "dht": false, "upnp": false, "lsd": false })
            .to_string(),
    )
    .unwrap();
    let (kept_file, kept) = make(&root, &content, "kept.mkv", true);
    let (free_file, free) = make(&root, &content, "free.mkv", false);
    // Downloads: their files are only elsewhere.
    let (a_file, a) = make(&root, &elsewhere, "a.bin", false);
    let (b_file, b) = make(&root, &elsewhere, "b.bin", false);

    let mut p = start(&state);
    assert_eq!(
        send(
            &mut p,
            json!({"queueing": {"queueing_enabled": true, "max_active_downloads": "1"}})
        ),
        None
    );
    assert_eq!(p.queueing["max_active_downloads"], 1);
    add(&mut p, &kept_file, &content, true);
    add(&mut p, &free_file, &content, true);
    add(&mut p, &a_file, &empty, false);
    add(&mut p, &b_file, &empty, false);
    wait(&mut p, "queued in order", |p| {
        p.data.torrents.len() == 4
            && field(p, &a, "priority") == 1
            && field(p, &b, "priority") == 2
            && field(p, &kept, "priority") == 0
    });
    let rows = p.published()["rows"].clone();
    let queue = |hash: &str| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == hash)
            .unwrap()["queue"]
            .clone()
    };
    assert_eq!(
        (queue(&a), queue(&b), queue(&kept)),
        (json!("1"), json!("2"), json!(""))
    );
    // One download at a time: the other waits, under "Queued".
    wait(&mut p, "one queued", |p| {
        p.data
            .torrents
            .values()
            .filter(|t| t["state"] == "queuedDL")
            .count()
            == 1
    });
    let queued = p.published()["filters"]["status"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "queued")
        .unwrap()["count"]
        .clone();
    assert_eq!(queued, 1);

    // Queue moves, and a move refused for a seed.
    assert_eq!(
        send(&mut p, json!({"queue": {"hashes": [b], "move": "top"}})),
        None
    );
    wait(&mut p, "b on top", |p| {
        field(p, &b, "priority") == 1 && field(p, &a, "priority") == 2
    });
    assert!(send(&mut p, json!({"queue": {"hashes": [kept], "move": "up"}})).is_some());

    // Options round-trip, and show in the Options tab.
    let options = json!({"options": {"hashes": [a], "dl_limit": "100", "up_limit": "50", "sequential": true, "first_last": true}});
    assert_eq!(send(&mut p, options), None);
    wait(&mut p, "a's options", |p| {
        field(p, &a, "dl_limit") == 102_400
            && field(p, &a, "up_limit") == 51_200
            && field(p, &a, "seq_dl") == true
            && field(p, &a, "f_l_piece_prio") == true
    });
    assert_eq!(
        send(
            &mut p,
            json!({"options": {"hashes": [a], "force_start": true}})
        ),
        None
    );
    wait(&mut p, "a forced", |p| field(p, &a, "force_start") == true);
    assert_eq!(
        send(
            &mut p,
            json!({"options": {"hashes": [a], "name": "Renamed"}})
        ),
        None
    );
    wait(&mut p, "a renamed", |p| field(p, &a, "name") == "Renamed");
    p.receive_json(&json!({"select": a}));
    let tab = p.published()["selected"]["options"].clone();
    assert_eq!(tab["dl_limit"], "100");
    assert_eq!(tab["sequential"], true);
    assert_eq!(tab["ratio"], "global");

    // A stop before the private tracker's minimum is refused; super
    // seeding is not a stop, and fires once at the limit.
    let stop = json!({"options": {"hashes": [kept], "share": {"ratio": "0.5", "minutes": "none", "inactive": "none", "action": "Stop"}}});
    let refused = send(&mut p, stop).unwrap();
    assert!(refused.contains("needs"), "{refused}");
    let global = json!({"queueing": {"max_ratio_enabled": true, "max_ratio": "0.5"}});
    assert!(
        send(&mut p, global)
            .unwrap()
            .contains("would stop torrents early")
    );
    let super_seed = json!({"options": {"hashes": [kept], "share": {"ratio": "0", "minutes": "none", "inactive": "none", "action": "EnableSuperSeeding"}}});
    assert_eq!(send(&mut p, super_seed), None);
    wait(&mut p, "kept super seeding", |p| {
        field(p, &kept, "super_seeding") == true
    });

    // A stop on a public seed fires once: started again, it stays started.
    let stop = json!({"options": {"hashes": [free], "share": {"ratio": "0", "minutes": "none", "inactive": "none", "action": "Stop"}}});
    assert_eq!(send(&mut p, stop), None);
    wait(&mut p, "free stopped", |p| {
        field(p, &free, "state") == "stoppedUP"
    });
    assert!(p.act(&actions::Action::Start(vec![free.clone()])));
    wait(&mut p, "free started", |p| {
        field(p, &free, "state") != "stoppedUP"
    });
    for _ in 0..5 {
        p.refresh();
        p.enforce_share_limits();
    }
    assert_ne!(field(&p, &free, "state"), "stoppedUP", "fired once");
    drop(p);

    // After a restart: the queue, the options, and what fired, all held.
    let mut p = start(&state);
    wait(&mut p, "all back", |p| {
        p.data.torrents.len() == 4
            && field(p, &b, "priority") == 1
            && field(p, &a, "priority") == 2
            && field(p, &a, "dl_limit") == 102_400
            && field(p, &a, "name") == "Renamed"
            && field(p, &a, "seq_dl") == true
            && field(p, &kept, "super_seeding") == true
            && field(p, &free, "ratio_limit") == 0.0
    });
    assert_eq!(p.queueing, Value::Null, "read only while Settings shows it");
    assert_eq!(send(&mut p, json!({"queueing": "read"})), None);
    assert_eq!(p.queueing["queueing_enabled"], true);
    for _ in 0..5 {
        p.refresh();
        p.enforce_share_limits();
    }
    assert_ne!(
        field(&p, &free, "state"),
        "stoppedUP",
        "not repeated after a restart"
    );
    drop(p);
    let _ = fs::remove_dir_all(&root);
}
