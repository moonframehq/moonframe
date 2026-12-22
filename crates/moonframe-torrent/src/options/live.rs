//! Per-torrent options, share limits and the queue against a real
//! qBittorrent: `RIPTIDE_QBITTORRENT_URL` (and the user name and password
//! variables) say where. It adds its own torrents from a temporary folder
//! qBittorrent can read, sets its preferences back, and removes them
//! (`cargo test -p moonframe-torrent options::live -- --ignored`). Run it
//! against a qBittorrent kept for tests: it turns queueing on meanwhile.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    crate::{
        Provider, account, actions,
        creator::{Job, Request},
        qbit::Client,
    },
    serde_json::{Value, json},
    std::{env, fs, path::Path, thread, time::Duration},
};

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

fn wait(provider: &mut Provider, what: &str, done: impl Fn(&Provider) -> bool) {
    for _ in 0..50 {
        provider.refresh();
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

fn send(provider: &mut Provider, message: Value) -> Option<String> {
    assert!(provider.configure(&message), "{message}");
    provider.action_error.clone()
}

#[test]
#[ignore = "needs a running qBittorrent kept for tests"]
fn options_share_limits_and_the_queue_on_qbittorrent() {
    let root = env::temp_dir().join(format!("riptide-options-live-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (content, elsewhere, empty) = (
        root.join("content"),
        root.join("elsewhere"),
        root.join("empty"),
    );
    for dir in [&content, &elsewhere, &empty] {
        fs::create_dir_all(dir).unwrap();
    }
    let (kept_file, kept) = make(&root, &content, "kept.mkv", true);
    let (free_file, free) = make(&root, &content, "free.mkv", false);
    let (a_file, a) = make(&root, &elsewhere, "a.bin", false);
    let (b_file, b) = make(&root, &elsewhere, "b.bin", false);

    let mut p = Provider {
        client: Some(Client::new(account(&Value::Null))),
        ..Provider::default()
    };
    p.refresh();
    assert!(p.connected, "{:?}", p.error);
    p.api = actions::Api::parse(
        &p.client
            .as_mut()
            .unwrap()
            .get_text("app/webapiVersion")
            .unwrap(),
    );
    let before = p
        .client
        .as_mut()
        .unwrap()
        .get_json("app/preferences")
        .unwrap();
    let queue = json!({"queueing": {"queueing_enabled": true, "max_active_downloads": "1", "max_ratio_enabled": false}});
    assert_eq!(send(&mut p, queue), None);
    for (file, folder, seed) in [
        (&kept_file, &content, true),
        (&free_file, &content, true),
        (&a_file, &empty, false),
        (&b_file, &empty, false),
    ] {
        assert!(
            p.act(&actions::Action::Add(actions::Add {
                files: vec![file.clone()],
                save_path: folder.display().to_string(),
                skip_check: seed,
                ..actions::Add::default()
            })),
            "{:?}",
            p.notices.last().map(|n| &n.body)
        );
    }
    let ours = [&kept, &free, &a, &b];
    wait(&mut p, "added and queued", |p| {
        ours.iter().all(|h| p.data.torrents.contains_key(*h))
            && field(p, &a, "priority").as_i64() < field(p, &b, "priority").as_i64()
            && field(p, &a, "priority").as_i64() > Some(0)
    });
    let (pa, pb) = (field(&p, &a, "priority"), field(&p, &b, "priority"));
    assert_eq!(
        send(&mut p, json!({"queue": {"hashes": [b], "move": "up"}})),
        None
    );
    wait(&mut p, "b moved up", |p| {
        field(p, &b, "priority") == pa && field(p, &a, "priority") == pb
    });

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
    assert_eq!(
        send(
            &mut p,
            json!({"options": {"hashes": [free], "super_seeding": true}})
        ),
        None
    );
    wait(&mut p, "free super seeding", |p| {
        field(p, &free, "super_seeding") == true
    });

    let stop = json!({"options": {"hashes": [kept], "share": {"ratio": "0.5", "minutes": "none", "inactive": "none", "action": "Stop"}}});
    assert!(send(&mut p, stop).unwrap().contains("needs"));
    let global = json!({"queueing": {"max_ratio_enabled": true, "max_ratio": "0.5", "max_ratio_act": "Stop"}});
    assert!(
        send(&mut p, global)
            .unwrap()
            .contains("would stop torrents early")
    );
    let share = json!({"options": {"hashes": [free], "share": {"ratio": "3", "minutes": "none", "inactive": "none"}}});
    assert_eq!(send(&mut p, share), None);
    wait(&mut p, "free's ratio limit", |p| {
        field(p, &free, "ratio_limit") == 3.0
    });
    p.receive_json(&json!({"select": free}));
    assert_eq!(p.published()["selected"]["options"]["ratio"], "3");

    // Put everything back.
    let restore: serde_json::Map<String, Value> = [
        "queueing_enabled",
        "max_active_downloads",
        "max_ratio_enabled",
        "max_ratio",
        "max_ratio_act",
    ]
    .iter()
    .map(|k| ((*k).to_owned(), before[*k].clone()))
    .collect();
    let client = p.client.as_mut().unwrap();
    client
        .post_form("app/setPreferences", &[(
            "json",
            &Value::Object(restore).to_string(),
        )])
        .unwrap();
    let hashes: Vec<&str> = ours.iter().map(|h| h.as_str()).collect();
    client
        .post_form("torrents/delete", &[
            ("hashes", &hashes.join("|")),
            ("deleteFiles", "false"),
        ])
        .unwrap();
    let _ = fs::remove_dir_all(&root);
}
