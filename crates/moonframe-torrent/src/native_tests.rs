//! Riptide's own engine through the provider, as the app drives it. The
//! session listens on loopback only, with DHT, local discovery and port
//! mapping off, so nothing leaves the machine.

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

fn loopback() -> &'static str {
    if cfg!(target_os = "macos") {
        "lo0"
    } else {
        "lo"
    }
}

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

fn settle(provider: &mut Provider) -> Value {
    thread::sleep(Duration::from_millis(400));
    provider.refresh();
    provider.published()
}

/// Wait (up to 10 s, as libtorrent works on its own threads) until
/// `hash`'s row shows `status`; return what was published then.
fn wait_status(provider: &mut Provider, hash: &str, status: &str) -> Value {
    let mut value = Value::Null;
    for _ in 0..50 {
        value = settle(provider);
        let row = value["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["id"] == hash);
        if row.is_some_and(|r| r["status"] == status) {
            return value;
        }
        thread::sleep(Duration::from_millis(200));
    }
    panic!("{hash} never showed {status}: {}", value["rows"]);
}

#[test]
fn the_native_engine_runs_the_app() {
    if !moonframe_libtorrent::available() {
        eprintln!("no libtorrent in this build: skipped");
        return;
    }
    let root = env::temp_dir().join(format!("riptide-native-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let state = root.join("state");
    let content = root.join("content");
    fs::create_dir_all(&state).unwrap();
    fs::create_dir_all(&content).unwrap();
    fs::write(
        state.join("native.json"),
        json!({ "interface": loopback(), "listen_port": 0, "dht": false, "upnp": false, "lsd": false, "save_path": content.display().to_string() })
            .to_string(),
    )
    .unwrap();

    // A private torrent of a file already here, as the creator makes it.
    let file = content.join("Prelinger sample.mkv");
    fs::write(&file, vec![7u8; 300_000]).unwrap();
    let output = root.join("sample.torrent");
    let job = Job::start(Request {
        source: file,
        output: output.clone(),
        trackers: "http://127.0.0.1:9/announce/0123456789abcdef0123456789abcdef".to_owned(),
        private: true,
        tag: "ARCHIVO".to_owned(),
        ..Request::default()
    });
    for _ in 0..200 {
        if job.progress().finished {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let hash = job.progress().hash.unwrap();

    let mut provider = start(&state);
    assert_eq!(provider.published()["engine"]["kind"], "native");
    assert!(
        provider.version.contains("libtorrent 2"),
        "{}",
        provider.version
    );
    provider.act(&actions::Action::Add(actions::Add {
        files: vec![output.display().to_string()],
        category: "Archive".to_owned(),
        tags: vec!["keep".to_owned()],
        save_path: content.display().to_string(),
        skip_check: true,
        ..actions::Add::default()
    }));
    assert_eq!(
        provider.notices.last().unwrap().level,
        "success",
        "{}",
        provider.notices.last().unwrap().body
    );
    let value = wait_status(&mut provider, &hash, "Seeding");
    let row = value["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == hash.as_str())
        .cloned()
        .unwrap();
    assert_eq!(row["private"], true);
    assert_eq!(row["category"], "Archive");
    assert_eq!(row["tags"], json!(["keep"]));

    // Pause everything, then resume exactly what ran.
    assert!(provider.pause_request(&json!({ "pause_all": true })));
    assert_eq!(wait_status(&mut provider, &hash, "Stopped")["paused"], 1);
    assert!(provider.pause_request(&json!({ "resume_all": true })));
    assert_eq!(wait_status(&mut provider, &hash, "Seeding")["paused"], 0);

    // A full info request by another consumer must not steal our cursor.
    let client = provider.client.as_mut().unwrap();
    let rid = provider.data.rid;
    let info = client.get_json("torrents/info").unwrap();
    assert_eq!(info[0]["hash"], hash);
    let delta = client
        .get_json(&format!("sync/maindata?rid={rid}"))
        .unwrap();
    assert_eq!(delta["full_update"], false);
    assert!(delta["torrents"][&hash].get("name").is_none());
    assert_eq!(delta["trackers"], json!({}));
    provider.data.apply(&delta);
    let stale = client
        .get_json(&format!("sync/maindata?rid={rid}"))
        .unwrap();
    assert_eq!(stale["full_update"], true);
    assert_eq!(stale["torrents"][&hash]["name"], row["name"]);
    provider.data.apply(&stale);

    // Preview and copy from the live client into a second loopback session.
    // Nothing starts on the destination, and the original stays up.
    let target = root.join("migration");
    fs::create_dir_all(&target).unwrap();
    fs::copy(state.join("native.json"), target.join("native.json")).unwrap();
    let mut destination = start(&target);
    destination.migration =
        Some(crate::migrate::Migration::preview(provider.client.take().unwrap()).unwrap());
    destination.import_step();
    assert_eq!(destination.published()["migration"]["done"], 0);
    destination.import(&json!("copy"));
    destination.import_step();
    let imported = settle(&mut destination);
    assert_eq!(
        imported["migration"]["issues"], 0,
        "{}",
        imported["migration"]
    );
    assert_eq!(imported["migration"]["copied"], 1);
    assert_eq!(imported["rows"][0]["status"], "Stopped");
    assert_eq!(imported["rows"][0]["tags"], json!(["keep"]));
    provider.client = Some(destination.migration.take().unwrap().into_source());
    drop(destination);
    assert_eq!(settle(&mut provider)["rows"][0]["status"], "Seeding");

    let run = |provider: &mut Provider, message: Value| {
        provider.act(&actions::parse(&message, Some(hash.as_str())).unwrap());
        assert_eq!(
            provider.notices.last().unwrap().level,
            "success",
            "{message}: {}",
            provider.notices.last().unwrap().body
        );
        settle(provider)
    };
    let status = |value: &Value| value["rows"][0]["status"].as_str().unwrap().to_owned();
    assert_eq!(
        status(&run(&mut provider, json!({ "stop": true }))),
        "Stopped"
    );
    assert_eq!(
        status(&run(&mut provider, json!({ "start": true }))),
        "Seeding"
    );
    let tagged = run(
        &mut provider,
        json!({ "tags": { "add": "cross-seed", "remove": "keep" } }),
    );
    assert_eq!(tagged["rows"][0]["tags"], json!(["cross-seed"]));

    provider.receive_json(&json!({ "select": hash, "tab": "trackers" }));
    provider.fetched = None;
    let value = settle(&mut provider);
    let trackers = value["selected"]["trackers"].as_array().unwrap();
    assert_eq!(
        trackers[0]["message"], "This torrent is private",
        "DHT is off for it"
    );
    let tracker = trackers
        .iter()
        .find(|t| t["url"].as_str().unwrap().starts_with("http"))
        .unwrap();
    assert_eq!(tracker["url"], "http://127.0.0.1:9/announce/••••••");
    provider.receive_json(&json!({ "tab": "files" }));
    provider.fetched = None;
    let value = settle(&mut provider);
    assert_eq!(value["selected"]["files"].as_array().unwrap().len(), 1);
    run(
        &mut provider,
        json!({ "file_priority": { "id": 0, "priority": 6 } }),
    );

    // The VPN guard's view: the interfaces qBittorrent would list, and the
    // binding it sets, answered by the native engine.
    let client = provider.client.as_mut().unwrap();
    let interfaces = client.get_json("app/networkInterfaceList").unwrap();
    assert!(
        interfaces
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["name"] == loopback())
    );
    client
        .post_form("app/setPreferences", &[(
            "json",
            &json!({ "current_network_interface": loopback(), "upnp": false }).to_string(),
        )])
        .unwrap();
    assert_eq!(
        client.get_json("app/preferences").unwrap()["current_network_interface"],
        loopback()
    );
    drop(provider);

    // Started again: the torrent, its category and tags come back.
    let mut provider = start(&state);
    let value = settle(&mut provider);
    let row = value["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == hash.as_str())
        .cloned()
        .expect("resumed");
    assert_eq!(row["category"], "Archive");
    assert_eq!(row["tags"], json!(["cross-seed"]));
    run(&mut provider, json!({ "remove": { "files": false } }));
    assert!(settle(&mut provider)["rows"].as_array().unwrap().is_empty());
    assert!(content.join("Prelinger sample.mkv").exists());
    let _ = fs::remove_dir_all(root);
}

/// Every torrent of a real qBittorrent (`RIPTIDE_QBITTORRENT_*`) moved into
/// a native engine on loopback, with categories, tags and save paths; it
/// leaves qBittorrent running them (no `stop`).
#[test]
#[ignore = "needs a running qBittorrent"]
fn live_move_from_qbittorrent() {
    let _live = crate::tests::LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = env::temp_dir().join(format!("riptide-move-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("native.json"),
        json!({ "interface": loopback(), "listen_port": 0, "dht": false, "upnp": false, "lsd": false }).to_string(),
    )
    .unwrap();
    let mut provider = start(&root);
    for pass in 0..2 {
        provider.import(&json!("preview"));
        provider.import(&json!("copy"));
        while provider.published()["migration"]["running"] == true {
            provider.import_step();
            provider.refresh();
        }
        let result = settle(&mut provider);
        let plan = &result["migration"];
        assert_eq!(plan["issues"], 0, "{plan}");
        if pass == 1 {
            assert_eq!(plan["copied"], 0);
        }
        assert_eq!(
            plan["total"].as_u64(),
            Some(plan["copied"].as_u64().unwrap() + plan["skipped"].as_u64().unwrap())
        );
    }
    drop(provider);
    let _ = fs::remove_dir_all(root);
}

/// The Web API the native engine serves for Sonarr, Radarr and the like,
/// spoken to by Riptide's own qBittorrent client: the same requests, the
/// same answers. A wrong password is refused.
#[test]
fn the_native_engine_serves_qbittorrents_web_api() {
    if !moonframe_libtorrent::available() {
        return;
    }
    let root = env::temp_dir().join(format!("riptide-webapi-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("content")).unwrap();
    fs::write(
        root.join("native.json"),
        json!({ "interface": loopback(), "listen_port": 0, "dht": false, "upnp": false, "lsd": false,
                "save_path": root.join("content").display().to_string(), "categories": { "tv-sonarr": "" } })
            .to_string(),
    )
    .unwrap();
    let mut provider = start(&root);
    let server = crate::webapi::serve(0).unwrap();
    let port = server.port;
    provider.web_api = Some((server, crate::webapi::Gate::new("secret".to_owned(), port)));

    // A tiny torrent to add, as Sonarr uploads one.
    fs::write(root.join("content").join("episode.mkv"), vec![3u8; 50_000]).unwrap();
    let job = Job::start(Request {
        source: root.join("content").join("episode.mkv"),
        output: root.join("episode.torrent"),
        trackers: "http://127.0.0.1:9/announce".to_owned(),
        ..Request::default()
    });
    while !job.progress().finished {
        thread::sleep(Duration::from_millis(10));
    }
    let bytes = fs::read(root.join("episode.torrent")).unwrap();
    let hash = job.progress().hash.unwrap();

    let url = format!("http://127.0.0.1:{port}");
    let arr = thread::spawn(move || {
        let account = |password: &str| crate::qbit::Account {
            url: url.clone(),
            username: "admin".to_owned(),
            password: password.to_owned(),
        };
        let mut wrong = crate::qbit::Remote::new(account("guess"));
        assert!(wrong.login().is_err(), "a wrong password is refused");
        let mut sonarr = crate::qbit::Remote::new(account("secret"));
        sonarr.login().unwrap();
        assert_eq!(sonarr.get_text("app/webapiVersion").unwrap(), "2.11.0");
        assert!(
            sonarr
                .get_text("app/version")
                .unwrap()
                .contains("libtorrent")
        );
        sonarr
            .post_multipart(
                "torrents/add",
                &[("category", "tv-sonarr"), ("skip_checking", "true")],
                &[("torrents", "episode.torrent", bytes.as_slice())],
            )
            .unwrap();
        let listed = sonarr.get_json("torrents/info?category=tv-sonarr").unwrap();
        let row = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["hash"] == hash.as_str())
            .cloned()
            .expect("listed");
        assert_eq!(row["category"], "tv-sonarr");
        assert!(
            sonarr
                .get_json("torrents/categories")
                .unwrap()
                .get("tv-sonarr")
                .is_some()
        );
        assert!(
            sonarr
                .get_json(&format!("torrents/properties?hash={hash}"))
                .unwrap()["save_path"]
                .is_string()
        );
        for route in ["rss/items?withData=true", "rss/rules"] {
            assert!(
                sonarr.get_json(route).is_err(),
                "private RSS data must stay local"
            );
        }
        // Network settings are Riptide's (the VPN guard's), not the API's.
        assert!(
            sonarr
                .post_form("app/setPreferences", &[(
                    "json",
                    r#"{"current_network_interface":""}"#
                )])
                .is_err()
        );
        // A category's folder is a save path: changed in Riptide alone.
        assert!(
            sonarr
                .post_form("torrents/editCategory", &[
                    ("category", "tv"),
                    ("savePath", "/tmp")
                ])
                .is_err()
        );
        // A page in a browser reaching the port by another name (DNS
        // rebinding), or from another site, is refused.
        let raw = |headers: &str| {
            use std::io::{Read, Write};
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(stream, "GET /api/v2/app/version HTTP/1.1\r\n{headers}\r\n").unwrap();
            let mut answer = String::new();
            let _ = stream.read_to_string(&mut answer);
            answer
        };
        assert!(raw("Host: evil.example:80\r\n").starts_with("HTTP/1.1 403"));
        assert!(
            raw(&format!(
                "Host: 127.0.0.1:{port}\r\nOrigin: http://evil.example\r\n"
            ))
            .starts_with("HTTP/1.1 403")
        );
        sonarr
            .post_form("torrents/delete", &[
                ("hashes", &hash),
                ("deleteFiles", "false"),
            ])
            .unwrap();
        assert!(
            sonarr
                .get_json("torrents/info")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["hash"] != hash.as_str())
        );
    });
    while !arr.is_finished() {
        provider.answer_api();
        thread::sleep(Duration::from_millis(20));
    }
    arr.join().unwrap();
    drop(provider);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_category_stays_under_the_default_folder() {
    use crate::native::category_name_ok;
    for good in ["tv", "tv/hd", "Linux ISOs", "a.b"] {
        assert!(category_name_ok(good), "{good}");
    }
    for bad in [
        "",
        "/etc",
        "../up",
        "tv/../../x",
        "tv//hd",
        ".",
        "C:\\x",
        "a\\b",
        "tv/",
    ] {
        assert!(!category_name_ok(bad), "{bad}");
    }
}

/// What an API client sends encoded is read decoded, and the guard's
/// partial proxy updates keep what they leave out.
#[test]
fn api_filters_are_decoded_and_proxy_updates_merge() {
    if !moonframe_libtorrent::available() {
        eprintln!("no libtorrent in this build: skipped");
        return;
    }
    let root = env::temp_dir().join(format!("riptide-decode-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let state = root.join("state");
    let content = root.join("content");
    fs::create_dir_all(&state).unwrap();
    fs::create_dir_all(&content).unwrap();
    fs::write(
        state.join("native.json"),
        json!({ "interface": loopback(), "listen_port": 0, "dht": false, "upnp": false, "lsd": false, "save_path": content.display().to_string() })
            .to_string(),
    )
    .unwrap();
    fs::write(content.join("episode.mkv"), vec![5u8; 40_000]).unwrap();
    let job = Job::start(Request {
        source: content.join("episode.mkv"),
        output: root.join("episode.torrent"),
        trackers: "http://127.0.0.1:9/announce".to_owned(),
        ..Request::default()
    });
    while !job.progress().finished {
        thread::sleep(Duration::from_millis(10));
    }
    let bytes = fs::read(root.join("episode.torrent")).unwrap();
    let mut client = Client::Native(Box::new(Native::start(&state, false).unwrap()));
    client
        .post_multipart(
            "torrents/add",
            &[("category", "Movies & TV"), ("stopped", "true")],
            &[("torrents", "episode.torrent", bytes.as_slice())],
        )
        .unwrap();
    let count = |client: &mut Client, path: &str| {
        client
            .get_json(path)
            .unwrap()
            .as_array()
            .map_or(0, Vec::len)
    };
    assert_eq!(
        count(&mut client, "torrents/info?category=Movies%20%26%20TV"),
        1
    );
    assert_eq!(
        count(&mut client, "torrents/info?category=Movies+%26+TV"),
        1
    );
    assert_eq!(
        count(&mut client, "torrents/info?category="),
        0,
        "the uncategorized"
    );
    assert_eq!(count(&mut client, "torrents/info"), 1);

    let set = |client: &mut Client, preferences: Value| {
        client
            .post_form("app/setPreferences", &[("json", &preferences.to_string())])
            .unwrap();
        let now = client.get_json("app/preferences").unwrap();
        (
            now["proxy_type"].as_str().unwrap_or("").to_owned(),
            now["proxy_ip"].as_str().unwrap_or("").to_owned(),
            now["proxy_port"].as_u64().unwrap_or(0),
        )
    };
    let socks = |ip: &str, port: u64| ("SOCKS5".to_owned(), ip.to_owned(), port);
    assert_eq!(
        set(
            &mut client,
            json!({ "proxy_type": "SOCKS5", "proxy_ip": "127.0.0.1", "proxy_port": 1080 })
        ),
        socks("127.0.0.1", 1080)
    );
    assert_eq!(
        set(&mut client, json!({ "proxy_port": 1081 })),
        socks("127.0.0.1", 1081)
    );
    assert_eq!(
        set(&mut client, json!({ "proxy_ip": "10.0.0.1" })),
        socks("10.0.0.1", 1081)
    );
    assert_eq!(set(&mut client, json!({ "proxy_type": "None" })).0, "None");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn guarded_storage_and_preferences_on_loopback() {
    if !moonframe_libtorrent::available() {
        return;
    }
    let root = env::temp_dir().join(format!("riptide-storage-{}", std::process::id()));
    let dir = root.join("files");
    let moved = root.join("moved");
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(&moved).unwrap();
    fs::write(root.join("native.json"),json!({"interface":loopback(),"listen_port":0,"lsd":false,"upnp":false,"dht":false,"save_path":dir}).to_string()).unwrap();
    let source = dir.join("film.mkv");
    fs::write(&source, vec![42; 32000]).unwrap();
    let mut hashes = Vec::new();
    let mut provider = start(&root);
    for tag in ["ONE", "TWO"] {
        let output = root.join(format!("{tag}.torrent"));
        let job = Job::start(Request {
            source: source.clone(),
            output: output.clone(),
            private: true,
            tag: tag.to_owned(),
            trackers: "http://127.0.0.1:9/announce".to_owned(),
            ..Request::default()
        });
        for _ in 0..200 {
            if job.progress().finished {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        hashes.push(job.progress().hash.unwrap());
        let add = actions::parse(
            &json!({"add":{"files":[output],"destination":dir,"stopped":true}}),
            None,
        )
        .unwrap();
        assert!(provider.act(&add));
    }
    assert_ne!(hashes[0], hashes[1]);
    let value = settle(&mut provider);
    assert_eq!(value["total"], 2);
    provider.choice.page = "library".into();
    fs::write(dir.join("untracked.bin"), b"unused").unwrap();
    provider.scan_library(&json!({"verify":true,"orphans":true}));
    for _ in 0..100 {
        provider
            .library
            .step(provider.client.as_mut(), provider.connected);
        if provider.published()["library"]["progress"].is_null() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let summary = provider.published();
    assert_eq!(
        summary["library"]["summary"]["counts"]["shared"], 2,
        "{}",
        summary["library"]
    );
    assert_eq!(summary["library"]["summary"]["counts"]["orphans"], 1);
    assert!(!summary.to_string().contains("untracked.bin"));
    let page = provider
        .library
        .rows(&json!({"kind":"shared","offset":0}))
        .unwrap();
    assert_eq!(page["rows"][0]["label"], "2 torrents");
    assert!(
        page["rows"][0]["detail"]
            .as_str()
            .unwrap()
            .ends_with("film.mkv")
    );
    crate::tests::draw_riptide("library", &summary, &[json!({"library_page":page})]);
    provider.scan_library(&json!({"cancel":true}));
    assert!(provider.published()["library"]["summary"].is_null());
    let client = provider.client.as_mut().unwrap();
    let export = json!({"kind":"export","hashes":[hashes[0]],"value":root});
    crate::storage::manage(client, &export).unwrap();
    assert!(
        crate::storage::manage(client, &export).is_err(),
        "never overwrite an export"
    );
    let bytes = fs::read(root.join(format!("{}.torrent", hashes[0]))).unwrap();
    let info = crate::metainfo::read(&bytes).unwrap();
    assert_eq!(info.hash, hashes[0]);
    assert!(!info.trackers.is_empty());
    assert!(
        client
            .post_form("torrents/delete", &[
                ("hashes", &hashes[0]),
                ("deleteFiles", "true")
            ])
            .is_err()
    );
    assert!(
        client
            .post_form("torrents/setLocation", &[
                ("hashes", &hashes[0]),
                ("location", moved.to_str().unwrap())
            ])
            .is_err()
    );
    assert!(source.is_file());
    client
        .post_form("torrents/delete", &[
            ("hashes", &hashes[1]),
            ("deleteFiles", "false"),
        ])
        .unwrap();
    let rename =
        json!({"manage":{"kind":"rename","hashes":[hashes[0]],"old":"film.mkv","value":"new.mkv"}});
    assert!(provider.configure(&rename));
    assert_eq!(provider.acted, (1, "manage"));
    for _ in 0..50 {
        if dir.join("new.mkv").exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(dir.join("new.mkv").exists());
    assert!(
        provider.configure(&json!({"manage":{"kind":"move","hashes":[hashes[0]],"value":moved}}))
    );
    for _ in 0..50 {
        if moved.join("new.mkv").exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(fs::read(moved.join("new.mkv")).unwrap(), vec![42; 32000]);
    assert!(provider.configure(&json!({"preferences":{"dl_limit":"120","alt_up_limit":"9"}})));
    assert_eq!(provider.preferences["dl_limit"], 120);
    drop(provider);
    let mut native = Native::start(&root, true).unwrap();
    let prefs = native.get_json("app/preferences").unwrap();
    assert_eq!(prefs["alt_up_limit"], 9 * 1024);
    assert_eq!(prefs["dl_limit"], 120 * 1024);
    let mut client = Client::Native(Box::new(native));
    let mut guard = crate::vpn::Guard::new(root.join("vpn.json"), "native").unwrap();
    guard
        .receive(&json!({"vpn":{"enabled":true,"interface":"missing-tunnel"}}))
        .unwrap();
    let mut data = crate::sync::Maindata::default();
    data.apply(&client.get_json("sync/maindata").unwrap());
    guard.tick(&mut client, &data, actions::Api::parse("2.11"));
    assert!(guard.holds());
    assert_eq!(guard.json()["state"], "blocked");
    guard.disconnected(&mut client);
    assert!(guard.holds());
    assert_eq!(guard.json()["state"], "unverified");
    drop(client);
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires SONARR_BIN and RADARR_BIN pointing to the installed executables"]
fn validate_arr_clients() {
    assert!(moonframe_libtorrent::available());
    let root = env::temp_dir().join(format!("riptide-arr-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("native.json"), json!({
        "interface":loopback(),"listen_port":0,"dht":false,"lsd":false,"upnp":false,"save_path":root,
    }).to_string()).unwrap();
    let mut provider = start(&root);
    let server = crate::webapi::serve(0).unwrap();
    let port = server.port;
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).unwrap();
    let password = format!("{secret:02x?}");
    provider.web_api = Some((server, crate::webapi::Gate::new(password.clone(), port)));
    let mut child = std::process::Command::new("python3")
        .arg("../../examples/riptide/validate_arr.py")
        .env("RIPTIDE_API_PORT", port.to_string())
        .env("RIPTIDE_API_PASSWORD", password)
        .spawn()
        .unwrap();
    let status = loop {
        provider.answer_api();
        if let Some(done) = child.try_wait().unwrap() {
            break done;
        }
        thread::sleep(Duration::from_millis(10));
    };
    let labels = provider
        .client
        .as_mut()
        .unwrap()
        .get_json("torrents/categories")
        .unwrap();
    drop(provider);
    fs::remove_dir_all(root).unwrap();
    assert!(status.success());
    for name in ["sonarr", "radarr"] {
        assert_eq!(labels[name]["name"], name);
    }
}

#[test]
fn server_profiles_switch_between_live_engines_without_sharing_credentials() {
    if !moonframe_libtorrent::available() {
        return;
    }
    let root = env::temp_dir().join(format!("riptide-servers-{}", std::process::id()));
    for name in ["local", "remote"] {
        let folder = root.join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("native.json"),
            json!({
                "interface":loopback(),"listen_port":0,"lsd":false,"dht":false,"upnp":false,
                "save_path":folder,"categories":{(name):""},
            })
            .to_string(),
        )
        .unwrap();
    }
    let mut local = start(&root.join("local"));
    let parked_rules = local.policies.clone();
    let file = root.join("servers.json");
    local.servers = crate::servers::Servers::open(file.clone(), "native").unwrap();
    let mut remote = start(&root.join("remote"));
    let api = crate::webapi::serve(0).unwrap();
    let port = api.port;
    let url = format!("http://127.0.0.1:{port}");
    let password = "session-only-1234";
    remote.web_api = Some((api, crate::webapi::Gate::new(password.into(), port)));
    let (shutdown, wait) = std::sync::mpsc::channel();
    let service = thread::spawn(move || {
        while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
            wait.recv_timeout(Duration::from_millis(10))
        {
            remote.answer_api();
        }
    });
    let profile = json!({"name":"Remote","url":url,"username":"admin","password":password});
    local.server_action(&profile).unwrap();
    local.servers = crate::servers::Servers::open(file.clone(), "native").unwrap();
    assert!(!fs::read_to_string(&file).unwrap().contains(password));
    local.password = Some(("http://wrong.invalid".into(), password.into()));
    assert!(local.change_server(&profile).is_err());
    assert_eq!(local.client.as_ref().unwrap().url(), "native");
    local.password = Some((url.clone(), password.into()));
    local.checked.insert("stale".into());
    local.change_server(&profile).unwrap();
    let start_time = std::time::Instant::now();
    while local.connecting() {
        local.finish_login();
        assert!(start_time.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(10));
    }
    assert!(local.action_error.is_none());
    assert!(local.checked.is_empty());
    assert!(local.password.is_none());
    assert!(
        parked_rules
            .index(&local.data, false)
            .is_current(&local.policies)
    );
    assert!(local.data.categories.contains_key("remote"));
    assert!(!local.data.categories.contains_key("local"));
    local.choice.page = "servers".into();
    let page = local.published();
    assert!(!page.to_string().contains(password));
    crate::tests::draw_riptide("servers", &page, &[json!({"profile":profile})]);
    local.server_action(&json!({"switch":"native"})).unwrap();
    assert!(local.data.categories.contains_key("local"));
    local.server_action(&json!({"switch":url})).unwrap();
    assert_eq!(local.client.as_ref().unwrap().url(), url);
    local.server_action(&json!({"switch":"native"})).unwrap();
    local
        .server_action(&json!({"forget":true,"url":url}))
        .unwrap();
    assert!(!local.server_page().to_string().contains(&url));
    drop(local);
    shutdown.send(()).unwrap();
    service.join().unwrap();
    fs::remove_dir_all(root).unwrap();
}
