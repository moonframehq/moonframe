//! The desktop side on Riptide's own engine: the schedule switches the
//! alternative limits, a program runs once confirmed with the torrent's name
//! as one argument, a watch folder adds and renames, and the `desktop` mod
//! is told what to show.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    crate::{
        Provider,
        creator::{Job, Request},
        native::Native,
        qbit::Client,
    },
    chrono::{Local, Timelike},
    moonframe_core::Data,
    moonframe_providers::{Event, Events, Handle, to_json},
    serde_json::{Value, json},
    std::{
        fs,
        path::Path,
        sync::{Arc, Mutex},
        thread,
        time::{Duration, SystemTime},
    },
};

fn host() -> (Handle, Arc<Mutex<Vec<Value>>>) {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let events: Events = {
        let sent = Arc::clone(&sent);
        Arc::new(move |event| {
            if let Event::Sent { to, msg, .. } = event
                && to == "desktop"
            {
                sent.lock().unwrap().push(to_json(&msg));
            }
        })
    };
    (
        Handle::new("torrent", Path::new("."), Data::Nil, events),
        sent,
    )
}

fn torrent(content: &Path, out: &Path, name: &str) {
    fs::create_dir_all(content).unwrap();
    fs::write(content.join(name), vec![7_u8; 40_000]).unwrap();
    let job = Job::start(Request {
        source: content.join(name),
        output: out.to_owned(),
        trackers: "http://127.0.0.1:9/announce".to_owned(),
        ..Request::default()
    });
    while !job.progress().finished {
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn schedule_program_and_watch_folders_on_the_native_engine() {
    if !moonframe_libtorrent::available() {
        eprintln!("no libtorrent in this build: skipped");
        return;
    }
    let root = std::env::temp_dir().join(format!("riptide-desktop-native-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let mut p = Provider {
        client: Some(Client::Native(Box::new(
            Native::start(&root.join("state"), false).unwrap(),
        ))),
        ..Provider::default()
    };
    p.desktop.open(root.join("desktop.json"));
    p.refresh();
    assert!(p.connected, "{:?}", p.error);
    let (host, sent) = host();

    // A window around now turns the alternative limits on.
    let hour = Local::now().hour();
    p.engine_automation(&json!({
        "scheduler_enabled": true, "schedule_from_hour": hour,
        "schedule_to_hour": (hour + 1) % 24, "scheduler_days": 0,
    }))
    .unwrap();
    p.refresh();
    assert_eq!(p.data.server["use_alt_speed_limits"], true);
    assert_eq!(p.desktop.engine["scheduler_enabled"], true);

    // A program not confirmed is refused; confirmed, it runs.
    let out = root.join("ran.txt");
    let line = format!(
        "/bin/sh -c 'printf %s \"$1\" > \"$2\"' sh %N {}",
        out.display()
    );
    let program = json!({
        "autorun_on_torrent_added_enabled": true,
        "autorun_on_torrent_added_program": line,
    });
    assert!(p.engine_automation(&program).is_err());
    let mut confirmed = program.clone();
    confirmed["confirm"] = json!(true);
    p.engine_automation(&confirmed).unwrap();
    assert_eq!(p.desktop.shared().settings["confirmed"], json!([line]));

    // A watch folder takes a settled .torrent, added stopped, and renames it.
    let watched = root.join("watched");
    fs::create_dir_all(&watched).unwrap();
    let file = watched.join("show.torrent");
    torrent(&root.join("content"), &file, "a; echo pwned %L.mkv");
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(60))
        .unwrap();
    assert!(p.receive_desktop(
        &host,
        &json!({"watch": {
            "path": watched.display().to_string(), "category": "tv", "start": false,
        }})
    ));
    p.desktop_step();
    p.desktop_tick(&host);
    assert!(watched.join("show.torrent.added").exists());
    assert!(!file.exists());
    for _ in 0..50 {
        p.refresh();
        p.desktop_step();
        p.desktop_tick(&host);
        if out.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    thread::sleep(Duration::from_millis(200));
    assert_eq!(fs::read_to_string(&out).unwrap(), "a; echo pwned %L.mkv");
    let row = p.data.torrents.values().next().unwrap();
    assert_eq!(row["category"], "tv");

    // The mod hears the Dock and awake state once, not every tick.
    p.desktop_step();
    p.desktop_tick(&host);
    let sent = sent.lock().unwrap();
    assert_eq!(sent.iter().filter(|m| m.get("awake").is_some()).count(), 1);
    assert_eq!(sent.iter().filter(|m| m.get("dock").is_some()).count(), 1);
    drop(sent);
    fs::remove_dir_all(root).unwrap();
}
