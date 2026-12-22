//! Several server sessions sharing the desktop side: one owner for the
//! settings, the background's news posted by the selected session, the
//! Dock and keeping awake summed over every server, and stops told only
//! once the server confirms them.

#![allow(clippy::unwrap_used)]

use {
    crate::{
        Provider,
        qbit::{Account, Client},
    },
    moonframe_core::Data,
    moonframe_providers::{Event, Events, Handle, to_json},
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{Arc, Mutex},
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

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("riptide-desktop-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A session on a server nothing answers at, as if connected.
fn session(url: &str) -> Provider {
    Provider {
        client: Some(Client::new(Account {
            url: url.to_owned(),
            ..Account::default()
        })),
        connected: true,
        ..Provider::default()
    }
}

fn feed(p: &mut Provider, delta: &Value) {
    p.data.apply(delta);
    p.desktop.observe(&p.data, delta);
}

#[test]
fn sessions_share_one_owner_and_the_selected_one_posts_for_all() {
    let dir = folder("shared");
    let (host, sent) = host();
    let mut front = session("http://127.0.0.1:1");
    front.desktop.open(dir.join("desktop.json"));
    let mut back = session("http://127.0.0.1:2");
    back.desktop.select(front.desktop.handle());

    // A change made through the selected session is the background's too.
    assert!(front.receive_desktop(&host, &json!({"desktop": {"awake": "downloading"}})));
    assert_eq!(back.desktop.shared().settings["awake"], "downloading");

    // News in the background: a completed download, a stop by a rule.
    feed(
        &mut back,
        &json!({"full_update": true, "torrents": {
            "aa": {"state": "downloading", "progress": 0.5, "size": 100, "name": "Show"},
            "bb": {"state": "uploading", "progress": 1.0, "name": "Film"},
        }}),
    );
    back.desktop.rule_stopped(&["bb".to_owned()]);
    back.desktop_step();
    front.desktop_step();
    front.desktop_tick(&host);
    {
        let sent = sent.lock().unwrap();
        // The background's download keeps the computer awake.
        assert!(sent.contains(&json!({"awake": true})));
        assert!(sent.contains(&json!({"dock": {"progress": 0.5, "badge": "1"}})));
        // The stop is not news before the server says so.
        assert!(!sent.iter().any(|m| m.get("notify").is_some()));
    }
    feed(
        &mut back,
        &json!({"torrents": {
            "aa": {"state": "uploading", "progress": 1.0},
            "bb": {"state": "stoppedUP"},
        }}),
    );
    back.desktop_step();
    front.desktop_tick(&host);
    let titles: Vec<Value> = sent
        .lock()
        .unwrap()
        .iter()
        .filter_map(|m| m.get("notify").map(|n| n["title"].clone()))
        .collect();
    assert_eq!(titles, [
        json!("Download complete"),
        json!("Seeding targets met: stopped")
    ]);
    // Each says which server it came from, for a click to select it.
    let first = sent
        .lock()
        .unwrap()
        .iter()
        .find_map(|m| m.get("notify").cloned())
        .unwrap();
    let server = crate::profiles::id("http://127.0.0.1:2");
    assert_eq!(first["id"], format!("torrent:{server}:aa"));

    // A newly selected session sends the Dock and awake state again.
    sent.lock().unwrap().clear();
    let mut next = session("http://127.0.0.1:3");
    next.desktop.select(front.desktop.handle());
    next.desktop_tick(&host);
    assert_eq!(sent.lock().unwrap().len(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn quiet_mode_is_each_servers_own() {
    let dir = folder("quiet");
    let mut a = session("http://127.0.0.1:1");
    a.desktop.open(dir.join("desktop.json"));
    a.desktop_step();
    std::fs::write(
        dir.join(format!(
            "quiet-{}.json",
            crate::profiles::id("http://127.0.0.1:1")
        )),
        r#"{"up_limit": 0, "alt_up_limit": 0, "until": 0}"#,
    )
    .unwrap();
    let mut b = session("http://127.0.0.1:2");
    b.desktop.select(a.desktop.handle());
    b.desktop_step();
    assert!(!b.desktop_json()["quiet"]["on"].as_bool().unwrap());
    let mut again = session("http://127.0.0.1:1");
    again.desktop.select(a.desktop.handle());
    again.desktop_step();
    assert!(again.desktop_json()["quiet"]["on"].as_bool().unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nothing_is_news_before_a_whole_list() {
    let mut p = session("http://127.0.0.1:1");
    // An answer that is not whole first: what it names was already there.
    feed(
        &mut p,
        &json!({"torrents": {"old": {"state": "uploading", "progress": 1.0}}}),
    );
    feed(
        &mut p,
        &json!({"torrents": {"new": {"state": "downloading", "progress": 0.1}}}),
    );
    assert_eq!(p.desktop.observer.added, ["new"]);
}
