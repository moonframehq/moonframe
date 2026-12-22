#![allow(clippy::unwrap_used)]
use {
    super::{FolderCollections, Place, Publisher},
    crate::{Provider, dir::scan, listing::Cache, watch::DirWatcher, workers::Event},
    moonframe_core::Data,
    moonframe_desktop::{
        CollectionAccess, CollectionAnchor, CollectionClient, CollectionGrant, CollectionHandle,
        CollectionQuery, CollectionRegistry, CollectionScope, CollectionSort, Error, HostId,
        MAX_COLLECTION_PAGE, ProviderId,
    },
    moonframe_providers::Handle,
    std::{
        fs,
        path::Path,
        sync::{Arc, mpsc},
        thread,
        time::{Duration, Instant},
    },
};

struct Shared {
    registry: CollectionRegistry,
    client: CollectionClient,
    folders: FolderCollections,
    publisher: Publisher,
    cache: Cache,
}

impl Shared {
    fn new(path: &Path) -> Self {
        let registry = CollectionRegistry::new();
        let folders = FolderCollections::register(
            &registry,
            HostId::new("host").unwrap(),
            ProviderId::new("cabinet").unwrap(),
        )
        .unwrap();
        let mut publisher = Publisher::default();
        publisher.install(Some(folders.clone()));
        let mut shared = Self {
            client: registry.client(),
            registry,
            folders,
            publisher,
            cache: Cache::default(),
        };
        shared.read(path);
        shared
    }

    fn read(&mut self, path: &Path) {
        let listing = scan(path, || false).map_err(|error| error.to_string());
        self.cache.store(path.into(), listing);
        self.publisher.publish(path, &self.cache);
    }

    fn scope(&self) -> CollectionScope {
        self.folders.current().unwrap()
    }

    fn grant(&self) -> CollectionGrant {
        self.registry
            .grant(&self.client, self.scope(), CollectionAccess {
                search: true,
                hidden: true,
            })
            .unwrap()
    }

    fn labels(&self, handle: &CollectionHandle) -> Vec<String> {
        let now = self.client.current(handle).unwrap();
        let page = self.client.page(handle, now.revision, 0, 256).unwrap();
        page.items.into_iter().map(|item| item.label).collect()
    }

    fn anchor(&self, handle: &CollectionHandle, label: &str) -> CollectionAnchor {
        let now = self.client.current(handle).unwrap();
        let page = self.client.page(handle, now.revision, 0, 256).unwrap();
        let index = page.items.iter().position(|i| i.label == label).unwrap();
        CollectionAnchor::new(self.scope(), page.items[index].id.clone(), index as u64)
    }

    fn seek(&self, handle: &CollectionHandle, anchor: &CollectionAnchor) -> Option<u64> {
        let now = self.client.current(handle).unwrap();
        self.client.seek(handle, now.revision, anchor).unwrap()
    }
}

#[test]
fn serves_filtered_sorted_pages_without_revealing_the_path() {
    let dir = tempfile::tempdir().unwrap();
    for (name, size) in [("b.txt", 3), ("a.txt", 9), (".secret", 1), ("c.md", 5)] {
        fs::write(dir.path().join(name), vec![0; size]).unwrap();
    }
    fs::create_dir(dir.path().join("folder")).unwrap();
    let shared = Shared::new(dir.path());
    assert!(matches!(
        shared.client.open(CollectionQuery::all(shared.scope())),
        Err(Error::Denied)
    ));
    let _grant = shared.grant();
    let mut query = CollectionQuery::all(shared.scope());
    let all = shared.client.open(query.clone()).unwrap().handle;
    assert_eq!(shared.labels(&all), ["folder", "a.txt", "b.txt", "c.md"]);
    let page = shared.client.page(&all, 1, 0, 256).unwrap();
    let wire = serde_json::to_string(&(&page, shared.scope())).unwrap();
    let name = dir.path().file_name().unwrap().to_str().unwrap();
    assert!(!wire.contains(name), "{wire}");
    assert_eq!(page.items[0].kind.as_str(), "folder");
    assert_eq!(page.items[1].size, Some(9));
    query.text = "TXT".into();
    query.sort = CollectionSort::Size;
    let text = shared.client.open(query.clone()).unwrap().handle;
    assert_eq!(shared.labels(&text), ["b.txt", "a.txt"]);
    query.text.clear();
    query.hidden = true;
    query.descending = true;
    let hidden = shared.client.open(query).unwrap().handle;
    assert!(shared.labels(&hidden).contains(&".secret".to_owned()));
}

#[test]
fn an_anchor_follows_a_rename_and_refuses_a_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    fs::write(path("m.txt"), "kept").unwrap();
    fs::write(path("x.txt"), "other").unwrap();
    let mut shared = Shared::new(dir.path());
    let _grant = shared.grant();
    let all = CollectionQuery::all(shared.scope());
    let handle = shared.client.open(all).unwrap().handle;
    let anchor = shared.anchor(&handle, "m.txt");
    fs::write(path("a.txt"), "inserted").unwrap();
    shared.read(dir.path());
    assert_eq!(shared.seek(&handle, &anchor), Some(1));
    fs::write(path("m.txt"), "edited in place").unwrap();
    fs::rename(path("m.txt"), path("z.txt")).unwrap();
    shared.read(dir.path());
    assert_eq!(shared.seek(&handle, &anchor), Some(2));
    // An atomic save puts another file at the same path.
    let anchor = shared.anchor(&handle, "z.txt");
    fs::write(path(".z.tmp"), "replacement").unwrap();
    fs::rename(path(".z.tmp"), path("z.txt")).unwrap();
    shared.read(dir.path());
    assert_eq!(shared.labels(&handle), ["a.txt", "x.txt", "z.txt"]);
    assert_eq!(shared.seek(&handle, &anchor), None);
}

#[test]
fn hard_links_stay_distinct_objects() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("one"), "shared").unwrap();
    fs::hard_link(dir.path().join("one"), dir.path().join("two")).unwrap();
    let shared = Shared::new(dir.path());
    let _grant = shared.grant();
    let all = CollectionQuery::all(shared.scope());
    let handle = shared.client.open(all).unwrap().handle;
    let (one, two) = (shared.anchor(&handle, "one"), shared.anchor(&handle, "two"));
    assert_ne!(one.item, two.item);
    assert_eq!(shared.seek(&handle, &one), Some(0));
    assert_eq!(shared.seek(&handle, &two), Some(1));
}

#[test]
fn only_changes_this_query_shows_make_a_revision() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), "").unwrap();
    let mut shared = Shared::new(dir.path());
    let _grant = shared.grant();
    let mut query = CollectionQuery::all(shared.scope());
    query.text = "txt".into();
    let handle = shared.client.open(query).unwrap().handle;
    let mut watch = shared.client.watch(&handle, 1).unwrap();
    fs::write(dir.path().join("b.md"), "").unwrap();
    shared.read(dir.path());
    assert_eq!(watch.try_recv(), Ok(None));
    fs::write(dir.path().join("c.txt"), "").unwrap();
    shared.publisher.missed(true);
    shared.read(dir.path());
    let event = watch.recv().unwrap();
    assert_eq!((event.revision, event.total, event.gap), (2, 2, true));
}

#[test]
fn leaving_or_losing_the_folder_ends_access() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("inner");
    fs::create_dir(&inner).unwrap();
    fs::write(inner.join("a"), "").unwrap();
    let mut shared = Shared::new(&inner);
    let grant = shared.grant();
    let all = CollectionQuery::all(shared.scope());
    let handle = shared.client.open(all.clone()).unwrap().handle;
    fs::set_permissions(&inner, fs::Permissions::from_mode(0o000)).unwrap();
    // Root ignores the mode, so this part cannot run as root.
    if fs::read_dir(&inner).is_err() {
        shared.read(&inner);
        assert_eq!(shared.client.current(&handle), Err(Error::Unavailable));
        assert_eq!(
            shared.client.page(&handle, 1, 0, 1),
            Err(Error::Unavailable)
        );
    }
    fs::set_permissions(&inner, fs::Permissions::from_mode(0o700)).unwrap();
    shared.read(&inner);
    assert_eq!(shared.labels(&handle), ["a"]);

    shared.publisher.leave();
    assert!(shared.folders.current().is_none());
    assert_eq!(shared.client.current(&handle), Err(Error::Stale));
    assert_eq!(shared.client.open(all.clone()), Err(Error::Unavailable));
    // Another folder at the same path is not what the person agreed to.
    fs::rename(&inner, dir.path().join("old")).unwrap();
    fs::create_dir(&inner).unwrap();
    shared.read(&inner);
    assert_ne!(shared.scope(), all.scope);
    assert_eq!(shared.client.open(all), Err(Error::Unavailable));
    drop(grant);
}

/// The real native provider, its watcher and a client on another thread.
#[test]
fn a_client_follows_the_live_provider_until_cabinet_leaves() {
    let dir = tempfile::tempdir().unwrap();
    // FSEvents reports the resolved spelling of a temporary folder.
    let root = dir.path().canonicalize().unwrap();
    let start = root.join("start");
    fs::create_dir(&start).unwrap();
    for i in 0..600 {
        fs::write(start.join(format!("item-{i}")), "").unwrap();
    }
    let registry = CollectionRegistry::new();
    let client = registry.client();
    let folders = FolderCollections::register(
        &registry,
        HostId::new("host").unwrap(),
        ProviderId::new("cabinet").unwrap(),
    )
    .unwrap();
    let settings = Data::map([
        ("start", start.to_str().unwrap().into()),
        ("writers", Data::List(vec!["browser".into()])),
    ]);
    let (published, snapshots) = mpsc::channel();
    let published = std::sync::Mutex::new(published);
    let host = Handle::new(
        "fs",
        &root,
        settings,
        Arc::new(move |event| {
            drop(event);
            let _ = published.lock().unwrap().send(());
        }),
    );
    let mut provider = crate::with_collections(
        root.join("images"),
        None,
        None,
        crate::ClipboardMoves::default(),
        folders.clone(),
    );
    provider.start(&host).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let scope = loop {
        if let Some(scope) = folders.current() {
            break scope;
        }
        snapshots
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
    };
    let _grant = registry
        .grant(&client, scope.clone(), CollectionAccess::default())
        .unwrap();
    let opened = client.open(CollectionQuery::all(scope)).unwrap();
    assert_eq!(opened.total, 600);
    let page = client
        .page(&opened.handle, opened.revision, 256, MAX_COLLECTION_PAGE)
        .unwrap();
    assert_eq!((page.items.len(), page.next), (256, Some(512)));
    let mut watch = client.watch(&opened.handle, opened.revision).unwrap();
    let (events, changes) = mpsc::channel();
    let worker = thread::spawn(move || {
        loop {
            let event = watch.recv();
            let done = event.is_err();
            events.send(event).unwrap();
            if done {
                break;
            }
        }
    });
    fs::write(start.join("added"), "").unwrap();
    let event = changes
        .recv_timeout(Duration::from_secs(20))
        .unwrap()
        .unwrap();
    assert_eq!(event.total, 601);
    provider.receive(
        &host,
        "browser",
        Data::map([("open_dir", root.to_str().unwrap().into())]),
    );
    let ended = loop {
        if let Err(error) = changes.recv_timeout(Duration::from_secs(20)).unwrap() {
            break error;
        }
    };
    assert_eq!(ended, Error::Unavailable);
    worker.join().unwrap();
}

#[test]
fn lost_events_reach_the_next_listing_as_a_gap() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    fs::write(path.join("a"), "").unwrap();
    let mut shared = Shared::new(path);
    let _grant = shared.grant();
    let all = CollectionQuery::all(shared.scope());
    let handle = shared.client.open(all).unwrap().handle;
    let (tx, _rx) = mpsc::channel();
    let watcher = DirWatcher::new(tx).unwrap();
    watcher.lose();
    let host = Handle::new("fs", path, Data::Nil, Arc::new(|_| {}));
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        watcher: Some(watcher),
        folders: std::mem::take(&mut shared.publisher),
        cache: std::mem::take(&mut shared.cache),
        scanning: Some(1),
        ..Provider::default()
    };
    provider.handle(&host, Event::Changed);
    fs::write(path.join("b"), "").unwrap();
    let listing = scan(path, || false).map_err(|error| error.to_string());
    provider.handle(
        &host,
        Event::Listing(1, path.into(), listing, String::new()),
    );
    let mut watch = shared.client.watch(&handle, 1).unwrap();
    assert!(watch.recv().unwrap().gap);
}

/// A volume without creation times, and a file that took over another's inode.
#[test]
fn files_without_a_creation_time_are_shown_but_never_followed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    for name in ["a.txt", "b.txt"] {
        fs::write(path.join(name), name).unwrap();
    }
    let listing = || {
        let mut entries = scan(path, || false).unwrap();
        for entry in &mut entries {
            entry.born = 0;
        }
        Some(Arc::new(entries))
    };
    let mut shared = Shared::new(path);
    let place = Place::of(path);
    shared.publisher.publish_as(path, place, listing());
    let _grant = shared.grant();
    let mut query = CollectionQuery::all(shared.scope());
    query.text = "txt".into();
    let handle = shared.client.open(query).unwrap().handle;
    assert_eq!(shared.labels(&handle), ["a.txt", "b.txt"]);
    let page = shared.client.page(&handle, 1, 0, 256).unwrap();
    assert_ne!(page.items[0].id, page.items[1].id);
    // The row is this object for as long as this listing is shown.
    let anchor = shared.anchor(&handle, "b.txt");
    assert_eq!(shared.seek(&handle, &anchor), Some(1));
    // The same name, inode, size and date may be another file by now.
    shared.publisher.publish_as(path, place, listing());
    assert_eq!(shared.labels(&handle), ["a.txt", "b.txt"]);
    assert_eq!(shared.seek(&handle, &anchor), None);
    let after = shared.anchor(&handle, "b.txt");
    assert_ne!(after.item, anchor.item);
}

#[test]
fn a_folder_without_a_creation_time_is_shared_for_one_visit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let mut shared = Shared::new(path);
    shared.publisher.leave();
    let place = Some(Place {
        device: 1,
        inode: 2,
        born: 0,
    });
    let listing = || Some(Arc::new(scan(path, || false).unwrap()));
    shared.publisher.publish_as(path, place, listing());
    let visit = shared.scope();
    let _grant = shared.grant();
    let all = CollectionQuery::all(visit.clone());
    let handle = shared.client.open(all.clone()).unwrap().handle;
    // An ordinary change keeps it, and so does a failure while it lasts.
    shared.publisher.publish_as(path, place, listing());
    assert!(shared.client.current(&handle).is_ok());
    for place in [place, None] {
        shared.publisher.publish_as(path, place, None);
        assert_eq!(shared.client.current(&handle), Err(Error::Unavailable));
        assert_eq!(shared.scope(), visit);
    }
    // What can be read again may have been replaced in between.
    shared.publisher.publish_as(path, place, listing());
    assert_ne!(shared.scope(), visit);
    assert_eq!(shared.client.current(&handle), Err(Error::Stale));
    assert_eq!(shared.client.open(all), Err(Error::Unavailable));
    let second = shared.scope();
    shared.publisher.leave();
    shared.publisher.publish_as(path, place, listing());
    assert_ne!(shared.scope(), second);
}
