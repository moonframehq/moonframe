//! Exercise the actual Cabinet modules with native rows and inspect provider messages.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    crate::{Provider, dir::scan},
    moonframe_core::{AppLayer, Data, Roots, Workspace},
    std::{fs, path::Path},
};

pub(crate) fn cabinet() -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::bundled(root.join("app"), vec![], AppLayer {
        path: root.join("examples/cabinet"),
        keep: vec![],
    });
    Workspace::open_with(roots, false, None)
}

/// Real Luau update + view work, excluding GPU presentation and input delivery.
/// `mode` is the view the rows are in: "list" or "columns".
pub(super) fn selection_times(
    snapshot: Data,
    mode: &str,
) -> (std::time::Duration, std::time::Duration) {
    let mut app = cabinet();
    app.set_host("fs", snapshot);
    app.send("shell", "shell", Data::map([("mode", mode.into())]));
    messages(&mut app);
    let mut samples = Vec::new();
    for i in 0..42 {
        let start = std::time::Instant::now();
        app.send("browser", "browser", "move-down".into());
        let elapsed = start.elapsed();
        // Columns look at the file picked; a list only when asked to.
        assert_eq!(messages(&mut app).is_empty(), mode == "list");
        if i >= 2 {
            samples.push(elapsed);
        }
    }
    samples.sort();
    (samples[20], samples[37])
}

pub(crate) fn messages(app: &mut Workspace) -> Vec<Data> {
    assert!(app.problems().is_empty(), "{:?}", app.problems());
    app.take_outbox()
        .into_iter()
        .filter(|(provider, ..)| provider == "fs")
        .map(|(_, _, msg)| msg)
        .collect()
}

#[test]
fn selection_stays_local_until_preview_and_filter_clears_destructive_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let file = path.join("one.txt");
    fs::write(&file, "one").unwrap();
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    let mut app = cabinet();
    app.set_host("fs", provider.snapshot());
    messages(&mut app);
    app.send("browser", "browser", "move-down".into());
    assert!(messages(&mut app).is_empty());
    app.send("shell", "shell", "toggle-inspector".into());
    assert!(
        messages(&mut app)
            .iter()
            .any(|msg| msg.get("preview").and_then(Data::as_str) == file.to_str())
    );
    app.send(
        "shell",
        "shell",
        Data::map([("query", "".into()), ("value", "missing".into())]),
    );
    assert!(
        messages(&mut app)
            .iter()
            .any(|msg| msg.get("filter").and_then(Data::as_str) == Some("missing"))
    );
    app.send("browser", "browser", "trash-selected".into());
    assert!(messages(&mut app).is_empty());
}

#[test]
fn cabinet_tools_open_without_running_an_agent_or_granting_file_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    fs::write(path.join("file.txt"), "example").unwrap();
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        assistant: Some("assistant".into()),
        ..Provider::default()
    };
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    let mut app = cabinet();
    app.set_host("fs", provider.snapshot());
    app.send("shell", "shell", "tools".into());
    app.send("browser", "browser", "move-down".into());
    for tool in [
        "assistant",
        "developer",
        "media",
        "search",
        "history",
        "storage",
    ] {
        app.send("shell", "shell", Data::map([("tool", tool.into())]));
        assert!(app.problems().is_empty(), "{tool}: {:?}", app.problems());
        assert!(
            !app.take_outbox()
                .iter()
                .any(|(name, _, msg)| name == "acp" || msg.get("agent_mcp").is_some())
        );
        app.send("shell", "shell", "close-tool".into());
        messages(&mut app);
    }
    let forbidden = serde_json::json!({"trash":[path.join("file.txt")]});
    assert!(provider.apply_message("assistant", &forbidden).is_err());
    let stale = serde_json::json!({"agent_mcp":true,"scope":"/elsewhere"});
    assert!(provider.apply_message("assistant", &stale).is_err());
    assert!(!provider.agent.enabled());
}

#[test]
fn cabinet_reveals_a_file_and_requests_only_its_preview_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let file = path.join("photo.png");
    fs::write(path.join("a.txt"), "other").unwrap();
    image::RgbImage::new(40, 20).save(&file).unwrap();
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    let snapshot = provider.snapshot();
    let mut app = cabinet();
    app.set_host("fs", snapshot.clone());
    messages(&mut app);
    app.send("shell", "shell", "toggle-inspector".into());
    let reveal = Data::map([
        ("go", path.to_str().unwrap().into()),
        ("select", file.to_str().unwrap().into()),
    ]);
    for _ in 0..2 {
        app.send("browser", "browser", reveal.clone());
        let open = messages(&mut app);
        assert!(
            open.iter()
                .any(|m| m.get("open_dir").and_then(Data::as_str) == path.to_str())
        );
        app.set_host("fs", snapshot.clone());
        let requests = messages(&mut app);
        assert!(
            requests
                .iter()
                .any(|m| m.get("preview").and_then(Data::as_str) == file.to_str()),
            "{requests:?}"
        );
        let mut ranges = requests.iter().filter_map(|m| m.get("thumbs"));
        let thumbs = ranges.next().unwrap();
        assert!(ranges.next().is_none());
        assert_eq!(thumbs.get("selected").and_then(Data::as_i64), Some(2));
        assert!(thumbs.get("revision").is_some());
    }
}

#[test]
fn cabinet_keeps_selected_images_while_scrolling_and_releases_them_on_close() {
    use {
        crate::workers::{Event, Workers},
        moonframe_providers::Handle,
        std::{
            sync::{Arc, mpsc},
            time::Duration,
        },
    };
    for link in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("listing");
        fs::create_dir(&path).unwrap();
        let target = if link {
            dir.path().join("target.png")
        } else {
            path.join("photo.png")
        };
        image::RgbImage::new(40, 20).save(&target).unwrap();
        let selected = if link {
            #[cfg(unix)]
            {
                let alias = path.join("Different name");
                std::os::unix::fs::symlink(&target, &alias).unwrap();
                alias
            }
            #[cfg(not(unix))]
            continue;
        } else {
            target.clone()
        };
        fs::write(path.join("z.txt"), "other").unwrap();
        let (tx, rx) = mpsc::channel();
        let host = Handle::new("fs", &path, Data::Nil, Arc::new(|_| {}));
        let mut provider = Provider {
            active: path.clone(),
            home: path.clone(),
            workers: Some(Workers::start(&tx, None)),
            ..Provider::default()
        };
        provider.writers.insert("browser".to_owned());
        let cache = dir.path().join("cache");
        provider.viewport.configure(cache.clone(), tx);
        provider
            .cache
            .store(path.clone(), Ok(scan(&path, || false).unwrap()));
        let mut app = cabinet();
        provider.publish(&host);
        app.set_host("fs", provider.last.clone().unwrap());
        messages(&mut app);
        app.send("shell", "shell", Data::map([("mode", "icons".into())]));
        let scroll = |first: i64| {
            Data::map([
                ("viewport", "icons".into()),
                ("cols", 1_i64.into()),
                ("tile", 96_i64.into()),
                ("first", first.into()),
                ("last", first.into()),
            ])
        };
        app.send("browser", "browser", scroll(1));
        app.send("browser", "browser", "move-down".into());
        app.send("shell", "shell", Data::map([("tool", "media".into())]));
        let apply = |provider: &mut Provider, app: &mut Workspace| {
            for msg in messages(app) {
                provider.handle(
                    &host,
                    Event::Message("browser".into(), moonframe_providers::to_json(&msg)),
                );
            }
        };
        apply(&mut provider, &mut app);
        let key = selected.to_str().unwrap();
        let image = |p: &Provider| {
            p.viewport
                .images
                .get(key)
                .and_then(Data::as_str)
                .map(std::path::PathBuf::from)
        };
        while provider.preview.is_none() || image(&provider).is_none() {
            provider.handle(&host, rx.recv_timeout(Duration::from_secs(5)).unwrap());
        }
        assert_eq!(
            provider
                .preview
                .as_ref()
                .unwrap()
                .get("preview_kind")
                .and_then(Data::as_str),
            Some("image")
        );
        let output = image(&provider).unwrap();
        assert!(output.starts_with(&cache));
        assert_eq!(image::open(&output).unwrap().width(), 40);
        if link {
            assert!(
                provider
                    .viewport
                    .images
                    .get(target.to_str().unwrap())
                    .is_none()
            );
        }
        app.send("browser", "browser", scroll(2));
        apply(&mut provider, &mut app);
        assert_eq!(image(&provider), Some(output));
        app.send("shell", "shell", "close-tool".into());
        apply(&mut provider, &mut app);
        assert!(image(&provider).is_none());
    }
}

#[test]
fn icons_request_only_rows_in_the_current_revision() {
    use std::{sync::mpsc, time::Duration};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let file = path.join("photo.png");
    image::RgbImage::new(40, 20).save(&file).unwrap();
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    provider.writers.insert("browser".to_owned());
    let (send, recv) = mpsc::channel();
    provider.viewport.configure(path.join("cache"), send);
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    let snapshot = provider.snapshot();
    provider.last = Some(snapshot.clone());
    let mut app = cabinet();
    app.set_host("fs", snapshot);
    app.send("shell", "shell", Data::map([("mode", "icons".into())]));
    messages(&mut app);
    app.send(
        "browser",
        "browser",
        Data::map([
            ("viewport", "icons".into()),
            ("cols", 4_i64.into()),
            ("tile", 96_i64.into()),
            ("first", 1_i64.into()),
            ("last", 2_i64.into()),
        ]),
    );
    let request = moonframe_providers::to_json(&messages(&mut app).pop().unwrap());
    let mut stale = request.clone();
    stale["thumbs"]["revision"] = serde_json::json!(-1);
    assert!(!provider.apply_message("browser", &stale).unwrap());
    assert!(provider.apply_message("browser", &request).unwrap());
    assert!(matches!(
        recv.recv_timeout(Duration::from_secs(5)),
        Ok(crate::workers::Event::Thumbnails)
    ));
    provider.viewport.collect();
    let output = provider
        .viewport
        .images
        .get(file.to_str().unwrap())
        .unwrap()
        .as_str()
        .unwrap();
    assert!(Path::new(output).starts_with(path.join("cache")));
    assert!(image::open(output).is_ok());
    app.set_host("fs", provider.snapshot());
    assert!(
        messages(&mut app).is_empty(),
        "completion created a request loop"
    );
}

#[test]
fn all_modes_render_large_virtual_directories() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    fs::write(path.join("file.txt"), "example").unwrap();
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    let mut entries = Vec::new();
    let template = scan(path, || false).unwrap().pop().unwrap();
    for i in 0..10_000 {
        let mut entry = template.clone();
        entry.name = format!("file-{i}.txt");
        entry.folded.clone_from(&entry.name);
        entry.path = path.join(&entry.name).to_string_lossy().into_owned();
        entries.push(entry);
    }
    provider.cache.store(path.into(), Ok(entries));
    let mut app = cabinet();
    app.set_host("fs", provider.snapshot());
    for mode in ["list", "icons", "columns", "gallery"] {
        app.send("shell", "shell", Data::map([("mode", mode.into())]));
        messages(&mut app);
    }
}

#[test]
fn icon_arrows_hold_the_column_and_quicklook_preserves_multiple_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    for i in 1..=7 {
        fs::write(path.join(format!("{i}.txt")), "photo").unwrap();
    }
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    let mut app = cabinet();
    app.set_host("fs", provider.snapshot());
    app.send("shell", "shell", Data::map([("mode", "icons".into())]));
    app.send(
        "browser",
        "browser",
        Data::map([
            ("viewport", "icons".into()),
            ("cols", 3_i64.into()),
            ("tile", 96_i64.into()),
            ("first", 1_i64.into()),
            ("last", 3_i64.into()),
        ]),
    );
    app.send("shell", "shell", "open-inspector".into());
    messages(&mut app);
    for (key, expected) in [
        ("move-down", 1),
        ("step-next", 2),
        ("step-next", 3),
        ("move-down", 6),
        ("move-down", 7),
        ("move-up", 6),
    ] {
        app.send("browser", "browser", key.into());
        let request = messages(&mut app)
            .into_iter()
            .find(|m| m.get("preview").is_some())
            .unwrap();
        assert_eq!(
            request.get("preview").and_then(Data::as_str),
            path.join(format!("{expected}.txt")).to_str()
        );
        assert_eq!(request.get("stepping").and_then(Data::as_bool), Some(true));
    }
    app.send("browser", "browser", "extend-up".into());
    messages(&mut app);
    app.send("browser", "browser", "quicklook-toggle".into());
    assert!(
        messages(&mut app)
            .iter()
            .any(|m| m.get("stepping").and_then(Data::as_bool) == Some(false))
    );
    app.send("browser", "browser", "quicklook-close".into());
    app.send("browser", "browser", "duplicate-selected".into());
    let duplicate = messages(&mut app).pop().unwrap();
    let Some(Data::List(items)) = duplicate.get("duplicate") else {
        panic!("expected a duplicate batch")
    };
    let mut paths: Vec<_> = items
        .iter()
        .filter_map(|d| d.as_str().map(Path::new).map(Path::to_owned))
        .collect();
    paths.sort();
    assert_eq!(paths, [path.join("5.txt"), path.join("6.txt")]);
    app.send("browser", "browser", "deselect-all".into());
    messages(&mut app);
    app.send("browser", "browser", "open-selected".into());
    assert!(messages(&mut app).is_empty());
}

#[test]
fn shelf_tracks_only_its_own_move_and_retains_failed_sources() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let first = path.join("a");
    let second = path.join("b");
    fs::write(&first, b"a").unwrap();
    fs::write(&second, b"b").unwrap();
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    let mut app = cabinet();
    app.set_host("fs", provider.snapshot());
    for msg in ["select-all", "shelf-add", "shelf-move"] {
        app.send("browser", "browser", msg.into());
    }
    let request = messages(&mut app).pop().unwrap();
    let id = moonframe_providers::to_json(&request)["move"]["ticket"]
        .as_u64()
        .unwrap();
    provider.last_error = Some("unrelated".into());
    provider.move_receipt = Some(crate::workers::move_receipt(id + 1, vec![]));
    app.set_host("fs", provider.snapshot());
    app.send("browser", "browser", "shelf-move".into());
    assert!(messages(&mut app).is_empty());
    provider.move_receipt = Some(crate::workers::move_receipt(id, vec![(
        first,
        path.join("copied"),
    )]));
    app.set_host("fs", provider.snapshot());
    app.send("browser", "browser", "shelf-move".into());
    let retry = messages(&mut app).pop().unwrap();
    assert_eq!(
        retry.get("move").unwrap().get("sources"),
        Some(&Data::List(vec![
            second.to_string_lossy().into_owned().into()
        ]))
    );
}

#[cfg(unix)]
#[test]
fn back_recovers_focus_but_never_targets_a_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let folder = path.join("folder");
    fs::create_dir(&folder).unwrap();
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    let mut app = cabinet();
    let mut publish = |app: &mut Workspace, location: &Path| {
        provider.active = location.to_owned();
        provider
            .cache
            .store(location.into(), Ok(scan(location, || false).unwrap()));
        app.set_host("fs", provider.snapshot());
        messages(app);
    };
    publish(&mut app, path);
    app.send("browser", "browser", "move-down".into());
    app.send("browser", "browser", "open-selected".into());
    publish(&mut app, &folder);
    app.send("browser", "browser", "back".into());
    publish(&mut app, path);
    app.send("browser", "browser", "open-selected".into());
    assert!(
        messages(&mut app)
            .iter()
            .any(|m| m.get("open_dir").and_then(Data::as_str) == folder.to_str())
    );
    publish(&mut app, &folder);
    fs::rename(&folder, path.join("saved")).unwrap();
    fs::create_dir(&folder).unwrap();
    app.send("browser", "browser", "back".into());
    publish(&mut app, path);
    app.send("browser", "browser", "trash-selected".into());
    assert!(messages(&mut app).is_empty());
}

fn row_storage(row: &moonframe_core::Node) -> *const moonframe_core::Node {
    let moonframe_core::Node::Stack(stack) = row else {
        panic!("expected a plain Cabinet list row");
    };
    assert!(!stack.children.is_empty());
    stack.children.as_ptr()
}

#[test]
fn cabinet_reuses_unchanged_rows_and_updates_selection_menus_and_actions() {
    use moonframe_core::{Action, Held, Node, Paint, Token};

    fn rows(app: &Workspace) -> &[Node] {
        assert!(app.problems().is_empty(), "{:?}", app.problems());
        &app.list("browser", "cabinet-list").unwrap().rows
    }
    fn selected(row: &Node) -> bool {
        let Node::Stack(stack) = row else {
            panic!("expected a stack")
        };
        stack
            .look
            .style
            .background
            .is_some_and(|c| c.paint == Paint::Token(Token::Accent))
    }
    fn click(row: &Node) -> &Data {
        let Node::Stack(stack) = row else {
            panic!("expected a stack")
        };
        assert!(stack.extras.held, "selection needs the click modifiers");
        let Some(Action::Send { msg, .. }) = &stack.action else {
            panic!("expected a click action")
        };
        msg
    }
    fn target(row: &Node) -> &str {
        click(row).get("pick").and_then(Data::as_str).unwrap()
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        fs::write(path.join(name), name).unwrap();
    }
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    let mut app = cabinet();
    app.set_host("fs", provider.snapshot());
    messages(&mut app);
    app.send("browser", "browser", "move-down".into());
    let first = rows(&app);
    assert!(selected(&first[0]));
    let unaffected = row_storage(&first[3]);
    app.send("browser", "browser", "move-down".into());
    let second = rows(&app);
    assert!(!selected(&second[0]) && selected(&second[1]));
    assert_eq!(row_storage(&second[3]), unaffected);
    let third = Data::from(target(&second[2]));
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    let range = shift.added_to(click(&second[2]));
    app.send("browser", "browser", range);
    assert!(selected(&rows(&app)[1]) && selected(&rows(&app)[2]));
    let toggle = Held {
        secondary: true,
        ..Held::default()
    }
    .added_to(click(&rows(&app)[1]));
    app.send("browser", "browser", toggle.clone());
    assert!(!selected(&rows(&app)[1]) && selected(&rows(&app)[2]));
    app.send("browser", "browser", toggle);
    assert!(selected(&rows(&app)[1]) && selected(&rows(&app)[2]));
    app.send(
        "browser",
        "browser",
        Data::map([("ctx_open", third), ("index", 3_i64.into())]),
    );
    assert!(matches!(&rows(&app)[2], Node::Popover(menu) if menu.open));
    app.send("browser", "browser", "ctx-close".into());
    assert!(selected(&rows(&app)[2]));
    assert_eq!(row_storage(&rows(&app)[3]), unaffected);
    assert!(messages(&mut app).is_empty());

    let old = target(&rows(&app)[3]).to_owned();
    let new = path.join("z.txt");
    fs::rename(old, &new).unwrap();
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    app.set_host("fs", provider.snapshot());
    assert_eq!(Path::new(target(&rows(&app)[3])), new);
}

/// Time selection in a real list window. Compare two release binaries with
/// CABINET_BENCH_APP pointing at each binary's matching Cabinet sources.
#[test]
#[ignore = "release benchmark for Cabinet list selection"]
fn cabinet_row_bench() {
    use std::time::Instant;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let profile = std::env::var_os("CABINET_BENCH_APP")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join("examples/cabinet"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    for i in 0..1000 {
        fs::write(path.join(format!("item-{i}.txt")), "hello").unwrap();
    }
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    let mut app = Workspace::open_with(
        Roots::bundled(root.join("app"), vec![], AppLayer {
            path: profile,
            keep: vec![],
        }),
        false,
        None,
    );
    let start = Instant::now();
    app.set_host("fs", provider.snapshot());
    let first = start.elapsed();
    messages(&mut app);
    let mut samples = Vec::new();
    let mut reused = 0;
    for i in 0..42 {
        let rows = &app.list("browser", "cabinet-list").unwrap().rows;
        assert_eq!(rows.len(), moonframe_core::ListWindow::FIRST.len);
        let before: Vec<_> = rows.iter().map(row_storage).collect();
        let start = Instant::now();
        app.send("browser", "browser", "move-down".into());
        let elapsed = start.elapsed();
        assert!(messages(&mut app).is_empty());
        if i >= 2 {
            samples.push(elapsed);
            let rows = &app.list("browser", "cabinet-list").unwrap().rows;
            reused += rows
                .iter()
                .map(row_storage)
                .zip(before)
                .filter(|(a, b)| a == b)
                .count();
        }
    }
    eprintln!(
        "first_ns={} reused={} selection_ns={:?}",
        first.as_nanos(),
        reused,
        samples
            .iter()
            .map(std::time::Duration::as_nanos)
            .collect::<Vec<_>>()
    );
    samples.sort();
    eprintln!(
        "Cabinet selection median {:?}, p95 {:?}, {:.1} rows reused per step",
        samples[20],
        samples[37],
        reused as f64 / samples.len() as f64
    );
}

#[test]
fn file_exchange_routes_clipboard_and_drop_operations_from_the_live_listing() {
    use moonframe_core::{CarryPhase, Held, Node, Pointer, Travel};
    fn file_pointer<'a>(node: &'a Node, path: &Path) -> Option<&'a Pointer> {
        let children: &[Node] = match node {
            Node::Stack(stack) => {
                if let Some(pointer) = stack.pointer.as_deref()
                    && let Some(carry) = pointer.carry.as_ref()
                    && carry.get("move_path").and_then(Data::as_str) == path.to_str()
                {
                    return Some(pointer);
                }
                &stack.children
            },
            Node::List(list) => &list.rows,
            _ => return None,
        };
        children.iter().find_map(|child| file_pointer(child, path))
    }
    fn action(app: &mut Workspace, msg: Data) -> Data {
        app.send("browser", "browser", msg);
        let mut sent = messages(app);
        let op = sent.pop().unwrap();
        assert!(sent.is_empty());
        op
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let folder = path.join("folder");
    fs::create_dir(&folder).unwrap();
    let file = path.join("a #1.txt");
    fs::write(&file, "example").unwrap();
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    provider
        .cache
        .store(path.into(), Ok(scan(path, || false).unwrap()));
    let Data::Map(mut snapshot) = provider.snapshot() else {
        panic!("expected fs snapshot")
    };
    snapshot.insert("system_clipboard".into(), true.into());
    let mut app = cabinet();
    app.set_host("fs", Data::Map(snapshot));
    messages(&mut app);
    app.send("browser", "browser", "select-all".into());
    assert!(messages(&mut app).is_empty());
    let selection = app
        .slot("browser")
        .unwrap()
        .state_field("selection")
        .unwrap();
    assert_eq!(
        selection.get(file.to_str().unwrap()),
        Some(&Data::Bool(false))
    );
    assert_eq!(
        selection.get(folder.to_str().unwrap()),
        Some(&Data::Bool(true))
    );
    for (key, expected) in [
        ("copy-selected", "copy"),
        ("copy-pathnames", "pathnames"),
        ("paste-here", "paste"),
        ("move-here", "move"),
    ] {
        let op = action(&mut app, key.into());
        let request = op.get("clipboard").unwrap();
        assert_eq!(request.get("action").and_then(Data::as_str), Some(expected));
        if matches!(expected, "copy" | "pathnames") {
            let Some(Data::List(paths)) = request.get("paths") else {
                panic!("missing paths")
            };
            assert!(paths.contains(&Data::from(file.to_str().unwrap())));
            assert!(paths.contains(&Data::from(folder.to_str().unwrap())));
        } else {
            assert_eq!(
                request.get("destination").and_then(Data::as_str),
                path.to_str()
            );
            assert!(request.get("paths").is_none());
        }
    }
    app.send("browser", "browser", "deselect-all".into());
    messages(&mut app);
    let pointers = |app: &Workspace| {
        let view = app.slot("browser").unwrap().view().unwrap();
        let dest = file_pointer(view, &folder).unwrap().clone();
        let carry = file_pointer(view, &file).unwrap().carry.clone().unwrap();
        (dest, carry)
    };
    let (dest, carry) = pointers(&app);
    assert_eq!(carry.get("file_drag").and_then(Data::as_bool), Some(true));
    for mode in ["icons", "columns", "gallery"] {
        app.send("shell", "shell", Data::map([("mode", mode.into())]));
        messages(&mut app);
        let (target, payload) = pointers(&app);
        assert_eq!(payload, carry, "{mode}");
        assert_eq!(target.drop, dest.drop, "{mode}");
        assert_eq!(target.accept, dest.accept, "{mode}");
    }
    let at = Travel {
        x: 0.5,
        y: 0.5,
        dx: 0.,
        dy: 0.,
        width: 80.,
        height: 24.,
    };
    let external = dest.drop_message(std::slice::from_ref(&file), &at).unwrap();
    let op = action(&mut app, external);
    assert_eq!(
        op.get("copy")
            .unwrap()
            .get("dest_dir")
            .and_then(Data::as_str),
        folder.to_str()
    );
    for (alt, key) in [(false, "drop"), (true, "copy")] {
        let internal = dest
            .accept_message(
                CarryPhase::Drop,
                &carry,
                "browser",
                &at,
                Held {
                    alt,
                    ..Held::default()
                },
                false,
            )
            .unwrap();
        let op = action(&mut app, internal);
        let job = op.get(key).unwrap();
        assert_eq!(job.get("dest_dir").and_then(Data::as_str), folder.to_str());
        assert_eq!(
            job.get("sources"),
            Some(&Data::List(vec![file.to_str().unwrap().into()]))
        );
    }
}

#[test]
fn file_exchange_requires_both_grants() {
    let mut provider = Provider::default();
    let msg = serde_json::json!({"clipboard":{"action":"paste","destination":"/tmp"}});
    provider.exchange.owner = Some("browser".into());
    assert!(
        provider
            .apply_message("browser", &msg)
            .unwrap_err()
            .contains("not permitted")
    );
    provider.writers.insert("other".into());
    assert!(
        provider
            .apply_message("other", &msg)
            .unwrap_err()
            .contains("not enabled")
    );
}
