//! The details pane on Riptide's own engine, through the provider as the
//! app drives it, on loopback only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::Journal,
    crate::{
        Provider, actions,
        creator::{Job, Request},
        native::Native,
        qbit::Client,
    },
    serde_json::{Value, json},
    std::{env, fs, path::Path, thread, time::Duration},
};

/// A torrent of a file of `size` bytes made in `content`, and its hash.
fn make(root: &Path, content: &Path, name: &str, private: bool) -> (String, String) {
    let file = content.join(name);
    fs::write(&file, vec![3u8; 200_000]).unwrap();
    let output = root.join(format!("{name}.torrent"));
    let job = Job::start(Request {
        source: file,
        output: output.clone(),
        trackers: "http://127.0.0.1:9/announce".to_owned(),
        private,
        ..Request::default()
    });
    for _ in 0..200 {
        if job.progress().finished {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    (job.progress().hash.unwrap(), output.display().to_string())
}

fn tab(provider: &mut Provider, hash: &str, tab: &str) -> Value {
    provider.choice.selected = Some(hash.to_owned());
    provider.receive_json(&json!({ "tab": tab }));
    provider.fetched = None;
    provider.fetch_details().unwrap();
    provider.published()["selected"][tab].clone()
}

fn last_notice(provider: &Provider) -> (&str, String) {
    let notice = provider.notices.last().unwrap();
    (notice.level, format!("{} · {}", notice.title, notice.body))
}

#[test]
fn the_details_pane_on_the_native_engine() {
    if !moonframe_libtorrent::available() {
        eprintln!("no libtorrent in this build: skipped");
        return;
    }
    let root = env::temp_dir().join(format!("riptide-details-pane-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (state, content) = (root.join("state"), root.join("content"));
    fs::create_dir_all(&state).unwrap();
    fs::create_dir_all(&content).unwrap();
    let lo = if cfg!(target_os = "macos") {
        "lo0"
    } else {
        "lo"
    };
    fs::write(
        state.join("native.json"),
        json!({ "interface": lo, "listen_port": 0, "dht": false, "upnp": false, "lsd": false,
            "save_path": content.display().to_string() })
        .to_string(),
    )
    .unwrap();
    let (public, public_file) = make(&root, &content, "public.bin", false);
    let (private, private_file) = make(&root, &content, "private.bin", true);

    let mut provider = Provider {
        client: Some(Client::Native(Box::new(
            Native::start(&state, false).unwrap(),
        ))),
        ..Provider::default()
    };
    provider.refresh();
    assert!(provider.connected, "{:?}", provider.error);
    let url = provider.client.as_ref().unwrap().url().to_owned();
    provider.journal = Journal::in_memory(&url);
    provider.keep_journal();
    for file in [public_file, private_file] {
        provider.act(&actions::Action::Add(actions::Add {
            files: vec![file],
            save_path: content.display().to_string(),
            skip_check: true,
            ..actions::Add::default()
        }));
    }
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(200));
        provider.refresh();
        provider.keep_journal();
        let done = |hash: &str| provider.data.torrents[hash]["state"] == "stalledUP";
        if provider.data.torrents.len() == 2 && done(&public) && done(&private) {
            break;
        }
    }

    let general = tab(&mut provider, &public, "general");
    let row = |label: &str| {
        general
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row[0] == label)
            .map(|row| row[1].clone())
    };
    assert_eq!(row("Info hash v1").unwrap(), public.as_str(), "{general}");
    assert!(
        row("Pieces").unwrap().as_str().unwrap().contains("(have"),
        "{general}"
    );
    assert!(row("Connections").is_some(), "{general}");

    let pieces = tab(&mut provider, &public, "pieces");
    assert_eq!(pieces["missing"], 0, "{pieces}");
    assert_eq!(
        pieces["bar"],
        json!([{ "from": 0.0, "to": 1.0, "kind": "have" }])
    );
    // A seed keeps no count of who has what: no availability bar.
    assert!(pieces["availability"].is_null(), "{pieces}");

    assert_eq!(tab(&mut provider, &public, "peers"), json!([]));
    assert_eq!(tab(&mut provider, &public, "sources"), json!([]));

    // Web seeds: add, edit, remove; none on a private torrent.
    provider.receive_details(
        &json!({ "web_seed": { "add": "https://a.example/x\nhttps://b.example/y" } }),
    );
    assert_eq!(
        last_notice(&provider).0,
        "success",
        "{:?}",
        last_notice(&provider)
    );
    let urls = |provider: &mut Provider| -> Vec<String> {
        let rows = tab(provider, &public, "sources");
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| r["url"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(urls(&mut provider), [
        "https://a.example/x",
        "https://b.example/y"
    ]);
    provider.receive_details(&json!({ "web_seed": { "edit": { "from": "https://a.example/x", "to": "https://c.example/z" } } }));
    provider.receive_details(&json!({ "web_seed": { "remove": "https://b.example/y" } }));
    assert_eq!(urls(&mut provider), ["https://c.example/z"]);
    provider.receive_details(&json!({ "web_seed": { "add": "ftp://nope" } }));
    assert_eq!(last_notice(&provider).0, "error");
    provider
        .receive_details(&json!({ "web_seed": { "hash": private, "add": "https://a.example/x" } }));
    assert!(
        last_notice(&provider).1.contains("private"),
        "{:?}",
        last_notice(&provider)
    );
    assert_eq!(tab(&mut provider, &private, "sources"), json!([]));
    // The routes refuse it too, whatever the hash's case.
    let upper = private.to_ascii_uppercase();
    for (path, form) in [
        ("torrents/addWebSeeds", vec![
            ("hash", upper.as_str()),
            ("urls", "https://a.example/x"),
        ]),
        ("torrents/editWebSeed", vec![
            ("hash", upper.as_str()),
            ("origUrl", "https://a.example/x"),
            ("newUrl", "https://b.example/y"),
        ]),
    ] {
        assert!(provider.post(path, &form).is_err(), "{path}");
    }
    assert_eq!(tab(&mut provider, &private, "sources"), json!([]));

    // Peers: added by address, never to a private torrent; bans are kept.
    provider.receive_details(
        &json!({ "add_peers": { "hash": public, "peers": "127.0.0.1:9, [::1]:9" } }),
    );
    assert_eq!(
        last_notice(&provider),
        ("success", "Connecting to 2 peers · ".to_owned())
    );
    provider.receive_details(&json!({ "add_peers": { "hash": public, "peers": "nope" } }));
    assert!(last_notice(&provider).1.contains("Not an ip:port: nope"));
    provider.receive_details(&json!({ "add_peers": { "hash": private, "peers": "127.0.0.1:9" } }));
    assert!(last_notice(&provider).1.contains("tracker alone"));
    provider.receive_details(&json!({ "ban_peers": ["10.9.8.7:6881"] }));
    assert_eq!(
        last_notice(&provider),
        ("success", "Banned 10.9.8.7 · ".to_owned())
    );
    let banned: Vec<String> =
        serde_json::from_slice(&fs::read(state.join("banned.json")).unwrap()).unwrap();
    assert_eq!(banned, ["10.9.8.7"]);

    // The journal saw both added, and a stop.
    provider.act(&actions::Action::Stop(vec![public.clone()]));
    for _ in 0..25 {
        thread::sleep(Duration::from_millis(200));
        provider.refresh();
        provider.keep_journal();
        if provider.data.torrents[&public]["state"]
            .as_str()
            .is_some_and(|s| s.starts_with("stopped"))
        {
            break;
        }
    }
    let journal = tab(&mut provider, &public, "journal");
    let kinds: Vec<&str> = journal
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"added") && kinds[0] == "stopped",
        "{journal} {:?} {:?}",
        provider.data.torrents[&public]["state"],
        last_notice(&provider)
    );
    drop(provider);
    let _ = fs::remove_dir_all(&root);
}
