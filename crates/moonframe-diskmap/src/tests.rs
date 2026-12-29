#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    crate::Provider,
    moonframe_core::{AppLayer, Data, Roots, Workspace},
    moonframe_providers::{Event, Handle, Native, to_json},
    serde_json::{Value, json},
    std::{
        fs,
        path::Path,
        sync::{Arc, Mutex},
        thread,
        time::{Duration, Instant},
    },
};

fn make_provider_and_log(settings: Data) -> (Provider, Handle, Arc<Mutex<Vec<Data>>>) {
    let published = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let published = Arc::clone(&published);
        Arc::new(move |event| {
            if let Event::Published { data, .. } = event {
                published.lock().unwrap().push(data);
            }
        })
    };
    let host = Handle::new("diskmap", Path::new("."), settings, events);
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    (provider, host, published)
}

fn wait_until_ready(
    provider: &mut Provider,
    host: &Handle,
    published: &Arc<Mutex<Vec<Data>>>,
) -> (Data, Value) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        provider.tick(host);
        if provider.active.is_none()
            && let Some(last) = published.lock().unwrap().last().cloned()
            && last.get("state").and_then(Data::as_str) == Some("ready")
        {
            let json = to_json(&last);
            return (last, json);
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!(
        "scan did not reach ready state in time; last: {:?}",
        published.lock().unwrap().last()
    );
}

#[test]
fn idle_startup_scans_nothing_and_ticks_stay_quiet() {
    let settings = Data::map([("in_memory", Data::Bool(true))]);
    let (mut provider, host, published) = make_provider_and_log(settings);
    assert_eq!(published.lock().unwrap().len(), 1);
    let initial = to_json(&published.lock().unwrap()[0]);
    assert_eq!(initial["state"], "idle");
    assert_eq!(initial["available"], true);

    // Idle ticks must never publish.
    for _ in 0..5 {
        provider.tick(&host);
    }
    assert_eq!(published.lock().unwrap().len(), 1);
}

#[test]
fn scans_directory_computes_treemap_dedups_hardlinks_and_drills_down_in_memory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Create a nested structure including a Cargo project with a `target/` build dir
    // so `disktree-core::classify` flags it as reclaimable BuildOutput.
    let project = root.join("mycrate");
    fs::create_dir_all(project.join("target")).unwrap();
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname = \"mycrate\"\n",
    )
    .unwrap();
    fs::write(project.join("src/main.rs"), vec![b'a'; 8_192]).unwrap();
    fs::write(project.join("target/artifact.bin"), vec![b'b'; 65_536]).unwrap();

    // Also create a pair of hardlinks to verify hardlink deduplication.
    let links = root.join("links");
    fs::create_dir_all(&links).unwrap();
    let orig = links.join("data.bin");
    fs::write(&orig, vec![b'c'; 32_768]).unwrap();
    let _ = fs::hard_link(&orig, links.join("data-copy.bin"));

    let settings = Data::map([("in_memory", Data::Bool(true))]);
    let (mut provider, host, published) = make_provider_and_log(settings);

    provider.receive(
        &host,
        "diskmap",
        moonframe_providers::from_json(&json!({ "scan": root.to_string_lossy() })).unwrap(),
    );
    let (_, ready) = wait_until_ready(&mut provider, &host, &published);

    let canonical_root = root.canonicalize().unwrap();
    assert_eq!(ready["root"].as_str(), canonical_root.to_str());
    assert_eq!(ready["focus"].as_str(), canonical_root.to_str());

    // Treemap tiles from disktree_core::treemap::layout should be present and bounded in [0, 1].
    let tiles = ready["tiles"].as_array().expect("tiles list");
    assert!(!tiles.is_empty(), "expected laid out treemap tiles");
    for tile in tiles {
        let left = tile["left"].as_f64().unwrap();
        let top = tile["top"].as_f64().unwrap();
        let width = tile["width"].as_f64().unwrap();
        let height = tile["height"].as_f64().unwrap();
        assert!((0.0..=1.01).contains(&left), "left={left}");
        assert!((0.0..=1.01).contains(&top), "top={top}");
        assert!(width >= 0.0 && left + width <= 1.01, "w={width}");
        assert!(height >= 0.0 && top + height <= 1.01, "h={height}");
    }

    // Both allocated and apparent bytes should be populated, and hardlinks counted once.
    let apparent = ready["total"]["apparent"].as_u64().unwrap();
    // 65536 + 8192 + ~27 + 32768 (counted once, NOT 65536 for both links) ~= 106_523.
    assert!(
        (100_000..130_000).contains(&apparent),
        "expected hardlink-deduped apparent total ~106 KiB, got {apparent}"
    );

    // Drill into `mycrate` in memory: must stay ready immediately with zero active scan.
    let canonical_project = canonical_root.join("mycrate");
    provider.receive(
        &host,
        "diskmap",
        moonframe_providers::from_json(&json!({ "focus": canonical_project.to_string_lossy() }))
            .unwrap(),
    );
    assert!(
        provider.active.is_none(),
        "drilling inside scanned root should not start a new scan"
    );
    let drilled = to_json(published.lock().unwrap().last().unwrap());
    assert_eq!(drilled["focus"].as_str(), canonical_project.to_str());
    assert_eq!(drilled["breadcrumbs"].as_array().unwrap().len(), 2);

    // Inside `mycrate`, `target` beside `Cargo.toml` must be classified as reclaimable build output.
    let nodes = drilled["nodes"].as_array().expect("nodes");
    let target_node = nodes
        .iter()
        .find(|n| n["name"].as_str() == Some("target"))
        .expect("target node");
    assert_eq!(target_node["reclaimable"], true);
    assert_eq!(target_node["reclaim_kind"], "build_output");

    // Switching metric to apparent and toggling depth runs in memory.
    provider.receive(
        &host,
        "diskmap",
        moonframe_providers::from_json(&json!({ "metric": "apparent", "max_depth": 1 })).unwrap(),
    );
    assert!(provider.active.is_none());
    let switched = to_json(published.lock().unwrap().last().unwrap());
    assert_eq!(switched["metric"], "apparent");
    assert_eq!(switched["max_depth"], 1);

    // Closing returns to idle and stops any work.
    provider.receive(&host, "diskmap", Data::from("close"));
    let closed = to_json(published.lock().unwrap().last().unwrap());
    assert_eq!(closed["state"], "idle");
}

#[test]
fn persistent_redb_cache_serves_warm_hit_on_second_scan() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("workspace");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("hello.txt"), vec![b'x'; 4096]).unwrap();

    let cache_path = dir.path().join("diskmap.redb");
    let settings = Data::map([(
        "cache_path",
        Data::from(cache_path.to_string_lossy().into_owned()),
    )]);
    let (mut provider, host, published) = make_provider_and_log(settings.clone());

    provider.receive(
        &host,
        "diskmap",
        moonframe_providers::from_json(&json!({ "scan": data_dir.to_string_lossy() })).unwrap(),
    );
    let (_, first) = wait_until_ready(&mut provider, &host, &published);
    assert_eq!(first["freshness"], "live");
    drop(provider);

    // Open a fresh provider pointing at the same redb cache: should serve a fresh cache hit.
    let (mut provider2, host2, published2) = make_provider_and_log(settings);
    provider2.receive(
        &host2,
        "diskmap",
        moonframe_providers::from_json(&json!({ "scan": data_dir.to_string_lossy() })).unwrap(),
    );
    let (_, second) = wait_until_ready(&mut provider2, &host2, &published2);
    assert_eq!(second["freshness"], "fresh");
}

fn cabinet() -> Workspace {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::bundled(repo_root.join("app"), vec![], AppLayer {
        path: repo_root.join("apps/cabinet"),
        keep: vec![],
    });
    Workspace::open_with(roots, false, None)
}

#[test]
fn cabinet_storage_map_mod_renders_diskmap_snapshot_without_errors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("Artwork")).unwrap();
    fs::write(root.join("Artwork/hero.png"), vec![1_u8; 16_384]).unwrap();
    fs::write(root.join("notes.txt"), vec![2_u8; 4_096]).unwrap();

    let settings = Data::map([("in_memory", Data::Bool(true))]);
    let (mut provider, host, published) = make_provider_and_log(settings);
    provider.receive(
        &host,
        "diskmap",
        moonframe_providers::from_json(&json!({ "scan": root.to_string_lossy() })).unwrap(),
    );
    let (snapshot, _) = wait_until_ready(&mut provider, &host, &published);

    let mut app = cabinet();
    let canonical = root.canonicalize().unwrap();
    app.set_host(
        "fs",
        Data::map([("path", Data::from(canonical.to_string_lossy().into_owned()))]),
    );
    app.set_host("diskmap", snapshot);
    app.send("shell", "shell", Data::map([("tool", "storage".into())]));
    assert!(app.problems().is_empty(), "{:?}", app.problems());

    // Confirm the diskmap mod asked provider:diskmap to scan the active folder.
    let outbox = app.take_outbox();
    assert!(
        outbox.iter().any(|(provider, _, msg)| {
            provider == "diskmap" && msg.get("scan").and_then(Data::as_str) == canonical.to_str()
        }),
        "expected diskmap mod to request scan of active folder; outbox={outbox:?}"
    );

    // Toggle table mode and close cleanly.
    app.send(
        "diskmap",
        "diskmap",
        Data::map([("diskmap_table", Data::Bool(true))]),
    );
    assert!(app.problems().is_empty(), "{:?}", app.problems());
    app.send("shell", "shell", "close-tool".into());
    assert!(app.problems().is_empty(), "{:?}", app.problems());
}

#[test]
fn cabinet_says_when_a_refresh_was_canceled_or_failed() {
    let mut app = cabinet();
    app.set_host("fs", Data::map([("path", "/home/me".into())]));
    app.send("shell", "shell", Data::map([("tool", "storage".into())]));
    let mut line = |freshness: &str| {
        let told = json!({
            "state": "ready", "freshness": freshness, "root": "/home/me", "root_name": "me",
            "scanned_label": "Dec 25 at 14:06",
            "total": { "items": 12, "files": 10, "allocated_label": "1 GiB", "apparent_label": "1 GiB" },
        });
        app.set_host("diskmap", moonframe_providers::from_json(&told).unwrap());
        assert!(app.problems().is_empty(), "{:?}", app.problems());
        format!("{:?}", app.slot("diskmap").unwrap().view().unwrap())
    };
    assert!(line("live").contains("12 items"));
    assert!(line("cached").contains("Refresh canceled · sizes from Dec 25 at 14:06"));
    assert!(line("error").contains("Could not refresh · sizes from Dec 25 at 14:06"));
}

#[test]
fn scanning_a_selected_folder_replaces_the_previous_map_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let child = root.join("Artwork");
    fs::create_dir(&child).unwrap();
    fs::write(child.join("hero.png"), [1; 4096]).unwrap();
    fs::write(root.join("outside.txt"), [2; 4096]).unwrap();

    let (mut provider, host, published) =
        make_provider_and_log(Data::map([("in_memory", Data::Bool(true))]));
    for path in [&root, &child] {
        provider.receive(
            &host,
            "diskmap",
            moonframe_providers::from_json(&json!({"scan": path})).unwrap(),
        );
        let initial = to_json(published.lock().unwrap().last().unwrap());
        assert_eq!(initial["root"].as_str(), path.to_str());
        if path == &child {
            assert!(
                initial["nodes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|node| node["name"] != "outside.txt")
            );
        }
        let (_, ready) = wait_until_ready(&mut provider, &host, &published);
        assert_eq!(ready["focus"].as_str(), path.to_str());
        provider.receive(&host, "diskmap", "close".into());
    }
}

#[test]
fn cabinet_storage_map_tracks_single_folder_selections() {
    let mut app = cabinet();
    let listing = json!({
        "path": "/photos",
        "directories": { "/photos": { "revision": 1, "total": 4, "entries": [
            {"name":"A", "path":"/photos/A", "dir":true},
            {"name":"B", "path":"/photos/B", "dir":true},
            {"name":"notes", "path":"/photos/notes", "dir":false},
            {"name":"link", "path":"/photos/link", "dir":true, "symlink":true}
        ]}}
    });
    app.set_host("fs", moonframe_providers::from_json(&listing).unwrap());
    let check = |app: &mut Workspace, target: &str, msg: Value, expected: Option<&str>| {
        app.send(
            target,
            target,
            moonframe_providers::from_json(&msg).unwrap(),
        );
        assert!(app.problems().is_empty(), "{:?}", app.problems());
        let outbox = app.take_outbox();
        let scans = outbox
            .iter()
            .filter(|(name, ..)| name == "diskmap")
            .filter_map(|(_, _, data)| data.get("scan")?.as_str())
            .collect::<Vec<_>>();
        assert_eq!(scans, expected.as_slice(), "{msg}");
    };
    let open = || json!({ "tool": "storage" });
    check(
        &mut app,
        "browser",
        json!({"pick":"/photos/A","index":1}),
        None,
    );
    check(&mut app, "shell", open(), Some("/photos/A"));
    check(&mut app, "browser", json!("move-down"), Some("/photos/B"));
    check(&mut app, "browser", json!("move-down"), None);
    check(&mut app, "browser", json!("move-down"), None);
    check(&mut app, "shell", open(), None);
    check(&mut app, "shell", open(), Some("/photos"));
    check(&mut app, "browser", json!("deselect-all"), None);
    check(&mut app, "browser", json!("select-all"), None);
    check(&mut app, "shell", json!("close-tool"), None);
    check(&mut app, "shell", open(), Some("/photos"));
    check(&mut app, "shell", json!("close-tool"), None);

    check(&mut app, "browser", json!("deselect-all"), None);
    check(&mut app, "browser", json!("move-down"), None);
    check(
        &mut app,
        "browser",
        json!("ctx-storage-map"),
        Some("/photos/A"),
    );
}

#[test]
fn cabinet_storage_map_reveals_nested_files_and_folders() {
    let mut app = cabinet();
    app.set_host("fs", Data::map([("path", "/photos".into())]));
    app.send("shell", "shell", Data::map([("tool", "storage".into())]));
    app.set_host(
        "diskmap",
        moonframe_providers::from_json(&json!({
            "root":"/photos", "focus":"/photos",
            "nodes":[{"name":"A","path":"/photos/A","dir":true}],
            "tiles":[
                {"name":"photo.jpg","path":"/photos/B/photo.jpg","dir":false},
                {"name":"C","path":"/photos/B/C","dir":true},
                {"name":"notes.txt","path":r"C:\notes.txt","dir":false},
                {"name":r"raw\1","path":r"/photos/D/raw\1","dir":false}
            ]
        }))
        .unwrap(),
    );
    app.take_outbox();
    app.send("diskmap", "diskmap", "diskmap-next".into());
    for (action, folder) in [
        (json!("diskmap-reveal"), "/photos/A"),
        (json!({"diskmap_open":"/photos/B/photo.jpg"}), "/photos/B"),
        (json!({"diskmap_open":r"C:\notes.txt"}), r"C:\"),
        (json!({"diskmap_open":r"/photos/D/raw\1"}), "/photos/D"),
    ] {
        app.send(
            "diskmap",
            "diskmap",
            moonframe_providers::from_json(&action).unwrap(),
        );
        assert!(app.problems().is_empty(), "{:?}", app.problems());
        let outbox = app.take_outbox();
        let opens = outbox
            .iter()
            .filter(|(name, ..)| name == "fs")
            .filter_map(|(_, _, msg)| msg.get("open_dir")?.as_str())
            .collect::<Vec<_>>();
        assert_eq!(opens, [folder]);
    }

    // A nested directory is only in the tile list. Opening it stays in the map.
    let tile = Data::map([("diskmap_pick", "/photos/B/C".into())]);
    app.send("diskmap", "diskmap", tile.clone());
    app.send("diskmap", "diskmap", tile);
    let outbox = app.take_outbox();
    assert!(outbox.iter().any(|(provider, _, msg)| {
        provider == "diskmap" && msg.get("focus").and_then(Data::as_str) == Some("/photos/B/C")
    }));
    app.send(
        "diskmap",
        "diskmap",
        Data::map([("diskmap_open", "/removed".into())]),
    );
    assert!(app.take_outbox().is_empty());
    assert!(app.problems().is_empty(), "{:?}", app.problems());
}

#[test]
fn cabinet_storage_map_pin_survives_navigation_until_unpinned_or_closed() {
    let mut app = cabinet();
    let listing = |path: &str, tab: i64| {
        json!({
            "path": path, "tab": tab,
            "directories": { (path): { "revision": 1, "total": 2, "entries": [
                {"name":"A", "path":format!("{path}/A"), "dir":true},
                {"name":"B", "path":format!("{path}/B"), "dir":true}
            ]}}
        })
    };
    let map_requests = |app: &mut Workspace| {
        assert!(app.problems().is_empty(), "{:?}", app.problems());
        app.take_outbox()
            .into_iter()
            .filter(|(name, ..)| name == "diskmap")
            .map(|(_, _, data)| to_json(&data))
            .collect::<Vec<_>>()
    };
    fn pin_control(node: &moonframe_core::Node) -> Option<(&Data, bool)> {
        use moonframe_core::{Action, Node};
        match node {
            Node::Stack(row) => {
                if let Some(Action::Send { to: None, msg }) = &row.action
                    && msg.as_str() == Some("toggle-storage-pin")
                {
                    return Some((msg, row.selected));
                }
                row.children.iter().find_map(pin_control)
            },
            Node::Split(split) => split
                .panes
                .iter()
                .flat_map(|pane| &pane.children)
                .find_map(pin_control),
            _ => None,
        }
    }
    let pin = |app: &mut Workspace, pressed: bool| {
        let (msg, selected) = pin_control(app.slot("shell").unwrap().view().unwrap()).unwrap();
        assert_eq!(selected, pressed);
        app.send("shell", "shell", msg.clone());
    };
    let open =
        |app: &mut Workspace| app.send("shell", "shell", Data::map([("tool", "storage".into())]));
    app.set_host(
        "fs",
        moonframe_providers::from_json(&listing("/photos", 0)).unwrap(),
    );
    app.send("browser", "browser", "move-down".into());
    open(&mut app);
    assert_eq!(map_requests(&mut app)[0]["scan"], "/photos/A");
    pin(&mut app, false);
    app.send("browser", "browser", "move-down".into());
    assert!(map_requests(&mut app).is_empty());
    app.send("tabs", "tabs", "new-tab".into());
    assert_eq!(
        app.slot("browser")
            .unwrap()
            .state_field("tab")
            .unwrap()
            .as_i64(),
        Some(1)
    );
    app.set_host(
        "fs",
        moonframe_providers::from_json(&listing("/photos", 1)).unwrap(),
    );
    app.send("browser", "browser", Data::map([("go", "/work".into())]));
    app.set_host(
        "fs",
        moonframe_providers::from_json(&listing("/work", 1)).unwrap(),
    );
    app.send("browser", "browser", "move-down".into());
    assert!(map_requests(&mut app).is_empty());
    assert_eq!(
        app.slot("diskmap")
            .unwrap()
            .state_field("path")
            .unwrap()
            .as_str(),
        Some("/photos/A")
    );

    pin(&mut app, true);
    let requests = map_requests(&mut app);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["scan"], "/work/A");
    app.send("browser", "browser", "move-down".into());
    assert_eq!(map_requests(&mut app)[0]["scan"], "/work/B");
    pin(&mut app, false);
    pin(&mut app, true);
    assert!(
        map_requests(&mut app).is_empty(),
        "same folder should keep its map"
    );
    pin(&mut app, false);
    app.send("shell", "shell", "close-tool".into());
    assert_eq!(map_requests(&mut app), [json!("close")]);
    open(&mut app);
    assert_eq!(map_requests(&mut app)[0]["scan"], "/work/B");
    app.send("browser", "browser", "move-up".into());
    assert_eq!(map_requests(&mut app)[0]["scan"], "/work/A");

    pin(&mut app, false);
    app.send("shell", "shell", "toggle-inspector".into());
    assert_eq!(map_requests(&mut app), [json!("close")]);
    assert!(pin_control(app.slot("shell").unwrap().view().unwrap()).is_none());
    open(&mut app);
    assert_eq!(map_requests(&mut app)[0]["scan"], "/work/A");
    assert!(
        !pin_control(app.slot("shell").unwrap().view().unwrap())
            .unwrap()
            .1
    );
}

#[test]
fn unpin_keeps_zoom_but_restores_the_browser_root_after_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Photos");
    let child = root.join("Exports");
    fs::create_dir_all(&child).unwrap();
    fs::write(child.join("cover.png"), [1; 4096]).unwrap();
    let (mut provider, host, published) =
        make_provider_and_log(Data::map([("in_memory", Data::Bool(true))]));
    let mut app = cabinet();
    app.set_host("fs", Data::map([("path", root.to_str().unwrap().into())]));
    let mut deliver = |app: &mut Workspace| {
        let requests = app
            .take_outbox()
            .into_iter()
            .filter(|(name, ..)| name == "diskmap")
            .collect::<Vec<_>>();
        assert_eq!(requests.len(), 1);
        for (_, sender, msg) in requests {
            provider.receive(&host, &sender, msg);
        }
        let (snapshot, ready) = wait_until_ready(&mut provider, &host, &published);
        app.set_host("diskmap", snapshot);
        ready
    };
    let toggle = |app: &mut Workspace| app.send("shell", "shell", "toggle-storage-pin".into());
    app.send("shell", "shell", Data::map([("tool", "storage".into())]));
    let opened = deliver(&mut app);
    let nested = child.canonicalize().unwrap();
    app.send(
        "diskmap",
        "diskmap",
        Data::map([("diskmap_focus", nested.to_str().unwrap().into())]),
    );
    let zoomed = deliver(&mut app);
    assert_eq!(zoomed["focus"].as_str(), nested.to_str());
    assert_eq!(zoomed["root"], opened["root"]);
    toggle(&mut app);
    toggle(&mut app);
    assert!(!app.take_outbox().iter().any(|(name, ..)| name == "diskmap"));
    app.send(
        "diskmap",
        "diskmap",
        Data::map([("diskmap_rescan", true.into())]),
    );
    let refreshed = deliver(&mut app);
    assert_eq!(refreshed["root"], zoomed["focus"]);
    toggle(&mut app);
    toggle(&mut app);
    let restored = deliver(&mut app);
    assert_eq!(restored["root"], opened["root"]);
    assert!(app.problems().is_empty(), "{:?}", app.problems());
}
