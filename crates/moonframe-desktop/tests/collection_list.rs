//! A second app's list over Cabinet's live folder: the real filesystem
//! provider and watcher, the registry, the bridge and a Luau view.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{Data, Workspace},
    moonframe_desktop::{
        CollectionAccess, CollectionClient, CollectionGrant, CollectionQuery, CollectionRegistry,
        HostId, ProviderId,
    },
    moonframe_fs::{ClipboardMoves, FolderCollections},
    moonframe_providers::{Event, Handle, Native, desktop::collection::CollectionProvider},
    std::{
        fs,
        path::Path,
        sync::{Arc, Mutex, mpsc},
        time::{Duration, Instant},
    },
};

const WAIT: Duration = Duration::from_secs(20);

fn host(name: &str, dir: &Path, settings: Data) -> (Handle, mpsc::Receiver<Data>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let handle = Handle::new(
        name,
        dir,
        settings,
        Arc::new(move |event| {
            if let Event::Published { data, .. } = event {
                let _ = tx.lock().unwrap().send(data);
            }
        }),
    );
    (handle, rx)
}

fn until(rx: &mpsc::Receiver<Data>, ready: impl Fn(&Data) -> bool) -> Data {
    let deadline = Instant::now() + WAIT;
    loop {
        let data = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        if ready(&data) {
            return data;
        }
    }
}

fn total(data: &Data) -> i64 {
    data.get("total").and_then(Data::as_i64).unwrap()
}

fn label(data: &Data, row: i64) -> Option<String> {
    let Some(Data::VirtualList(rows)) = data.get("entries") else {
        panic!("not virtual")
    };
    let field = rows.field(row as usize - 1, "label")?;
    field.as_str().map(str::to_owned)
}

fn selected(data: &Data) -> Option<i64> {
    data.get("selected").and_then(Data::as_i64)
}

/// The same request, stamped with the revision on screen.
fn with_revision(data: &Data, fields: Vec<(&'static str, Data)>) -> Data {
    let revision = data.get("revision").unwrap().clone();
    Data::map(fields.into_iter().chain([("revision", revision)]))
}

struct Files {
    _dir: tempfile::TempDir,
    start: std::path::PathBuf,
    provider: Box<dyn Native>,
    host: Handle,
    client: CollectionClient,
    grant: Option<CollectionGrant>,
    query: CollectionQuery,
}

fn files(count: usize) -> Files {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let start = root.join("start");
    fs::create_dir(&start).unwrap();
    for i in 0..count {
        fs::write(start.join(format!("item-{i}")), "").unwrap();
    }
    let registry = CollectionRegistry::new();
    let folders = FolderCollections::register(
        &registry,
        HostId::new("host").unwrap(),
        ProviderId::new("cabinet").unwrap(),
    )
    .unwrap();
    let mut provider = moonframe_fs::with_collections(
        root.join("images"),
        None,
        None,
        ClipboardMoves::default(),
        folders.clone(),
    );
    let settings = Data::map([
        ("start", start.to_str().unwrap().into()),
        ("writers", Data::List(vec!["browser".into()])),
    ]);
    let (host, published) = host("fs", &root, settings);
    provider.start(&host).unwrap();
    until(&published, |_| folders.current().is_some());
    let client = registry.client();
    let query = CollectionQuery::all(folders.current().unwrap());
    let grant = registry
        .grant(&client, query.scope.clone(), CollectionAccess::default())
        .unwrap();
    Files {
        _dir: dir,
        start,
        provider,
        host,
        client,
        grant: Some(grant),
        query,
    }
}

#[test]
fn another_app_pages_selects_and_follows_cabinets_folder() {
    let mut files = files(3000);
    let mut list = CollectionProvider::new(files.client.clone(), files.query.clone(), "picker");
    let (host, published) = host("list", &files.start, Data::Nil);
    list.start(&host).unwrap();
    assert!(!list.needs_tick());
    let first = until(&published, |data| total(data) == 3000);
    assert_eq!(label(&first, 1).unwrap(), "item-0");
    assert_eq!(label(&first, 256).unwrap(), "item-255");
    assert!(label(&first, 257).is_none(), "nothing beyond the page");

    let show = |data: &Data, first: i64, last: i64| {
        Data::map([(
            "show",
            with_revision(data, vec![("first", first.into()), ("last", last.into())]),
        )])
    };
    // Another mod cannot drive it, and an old revision loads nothing.
    list.receive(&host, "stranger", show(&first, 1000, 1040));
    let old = Data::map([("revision", "0".into())]);
    list.receive(&host, "picker", show(&old, 1000, 1040));
    assert!(published.try_recv().is_err());
    list.receive(&host, "picker", show(&first, 1000, 1040));
    let scrolled = until(&published, |data| label(data, 1001).is_some());
    assert_eq!(label(&scrolled, 1001).unwrap(), "item-1000");
    assert!(label(&scrolled, 1).is_none(), "old pages are released");
    // An absurd range is bounded.
    list.receive(&host, "picker", show(&first, 1, i64::MAX));
    let bounded = until(&published, |data| label(data, 1).is_some());
    assert!(label(&bounded, 1024).is_some() && label(&bounded, 1025).is_none());

    list.receive(
        &host,
        "picker",
        with_revision(&bounded, vec![("select", 11_i64.into())]),
    );
    let chosen = until(&published, |data| selected(data).is_some());
    assert_eq!(
        label(&chosen, selected(&chosen).unwrap()).unwrap(),
        "item-10"
    );
    fs::write(files.start.join("a-first"), "").unwrap();
    let moved = until(&published, |data| total(data) == 3001);
    assert_eq!(selected(&moved), Some(12));
    assert_eq!(label(&moved, 12).unwrap(), "item-10");

    // Replaced by another file under the same name and at the same row.
    fs::write(files.start.join(".new"), "new").unwrap();
    fs::rename(files.start.join(".new"), files.start.join("item-10")).unwrap();
    let lost = until(&published, |data| {
        data.get("lost") == Some(&Data::Bool(true))
    });
    assert_eq!(selected(&lost), None);
    assert_eq!(label(&lost, 12).unwrap(), "item-10");

    // Cabinet leaves the folder.
    let parent = files.start.parent().unwrap().to_str().unwrap().to_owned();
    files.provider.receive(
        &files.host,
        "browser",
        Data::map([("open_dir", parent.into())]),
    );
    let gone = until(&published, |data| {
        data.get("state").and_then(Data::as_str) == Some("unavailable")
    });
    assert_eq!(total(&gone), 0);
    assert_eq!(gone.get("code").and_then(Data::as_str), Some("unavailable"));
}

#[test]
fn revoking_clears_the_rows_and_reopening_needs_a_grant() {
    let mut files = files(3);
    let mut list = CollectionProvider::new(files.client.clone(), files.query.clone(), "picker");
    let (host, published) = host("list", &files.start, Data::Nil);
    list.start(&host).unwrap();
    until(&published, |data| total(data) == 3);
    drop(files.grant.take());
    let denied = until(&published, |data| total(data) == 0);
    assert_eq!(denied.get("code").and_then(Data::as_str), Some("denied"));
    list.receive(&host, "picker", Data::map([("reopen", true.into())]));
    assert!(published.recv_timeout(Duration::from_millis(50)).is_err());
}

#[test]
fn a_luau_view_draws_rows_and_placeholders_from_the_list() {
    let files = files(600);
    let mut list = CollectionProvider::new(files.client.clone(), files.query.clone(), "main");
    let (host, published) = host("list", &files.start, Data::Nil);
    list.start(&host).unwrap();
    let data = until(&published, |data| total(data) == 600);
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("main.luau"),
        r#"return mod {
            view = function(state, app)
                local list = app.list
                return ui.column {
                    ui.text(tostring(list.total)),
                    ui.text(list.entries[1].label),
                    ui.text(if list.entries[600] then "loaded" else "waiting"),
                }
            end,
        }"#,
    )
    .unwrap();
    let mut ws = Workspace::open(app.path(), false);
    ws.set_host("list", data);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let tree = format!("{:?}", ws.slot(moonframe_core::SHELL).unwrap().view());
    for text in ["600", "item-0", "waiting"] {
        assert!(tree.contains(text), "{text} in {tree}");
    }
}
