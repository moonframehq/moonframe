//! Contract tests with an in-memory owner. The real folder source is tested
//! in moonframe-fs.
#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::{
        CollectionAccess, CollectionAnchor, CollectionClient, CollectionGrant, CollectionId,
        CollectionItem, CollectionLease, CollectionPage, CollectionProjection, CollectionQuery,
        CollectionRegistry, CollectionScope, CollectionSnapshot, CollectionSource, Error, HostId,
        ItemId, Kind, MAX_COLLECTION_HANDLES, MAX_COLLECTION_PAGE, MAX_QUERY_BYTES, ProviderId,
    },
    std::{
        sync::{Arc, Mutex, mpsc},
        thread,
        time::Duration,
    },
};

#[derive(Debug)]
struct Rows(Vec<String>);

impl CollectionSnapshot for Rows {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn item(&self, index: usize) -> Option<CollectionItem> {
        let id = self.0.get(index)?;
        Some(CollectionItem {
            id: ItemId::new(id.clone()).unwrap(),
            kind: Kind::text(),
            label: id.to_uppercase(),
            size: None,
            modified: None,
        })
    }

    fn find(&self, id: &ItemId) -> Option<usize> {
        self.0.iter().position(|row| row == id.as_str())
    }
}

type Contents = Arc<Mutex<Result<Arc<Rows>, Error>>>;

struct Memory(Contents);
struct View(Contents);

impl CollectionSource for Memory {
    fn open(
        &self,
        _: &CollectionQuery,
        _: CollectionAccess,
    ) -> Result<Box<dyn CollectionProjection>, Error> {
        Ok(Box::new(View(self.0.clone())))
    }
}

impl CollectionProjection for View {
    fn refresh(&mut self) -> Result<Arc<dyn CollectionSnapshot>, Error> {
        let rows = self.0.lock().unwrap().clone()?;
        Ok(rows)
    }
}

struct Fixture {
    registry: CollectionRegistry,
    client: CollectionClient,
    lease: CollectionLease,
    scope: CollectionScope,
    contents: Contents,
}

fn rows(names: &[&str]) -> Arc<Rows> {
    Arc::new(Rows(names.iter().map(|name| (*name).to_owned()).collect()))
}

impl Fixture {
    fn new(names: &[&str]) -> Self {
        let registry = CollectionRegistry::new();
        let contents: Contents = Arc::new(Mutex::new(Ok(rows(names))));
        let lease = registry
            .register(
                HostId::new("host").unwrap(),
                ProviderId::new("memory").unwrap(),
                Arc::new(Memory(contents.clone())),
            )
            .unwrap();
        let scope = lease.scope(CollectionId::new("folder").unwrap());
        Self {
            client: registry.client(),
            registry,
            lease,
            scope,
            contents,
        }
    }

    fn grant(&self) -> CollectionGrant {
        self.registry
            .grant(
                &self.client,
                self.scope.clone(),
                CollectionAccess::default(),
            )
            .unwrap()
    }

    fn query(&self) -> CollectionQuery {
        CollectionQuery::all(self.scope.clone())
    }

    fn set(&self, next: Result<Arc<Rows>, Error>) {
        *self.contents.lock().unwrap() = next;
        self.lease.changed(&self.scope.collection, false);
    }

    fn anchor(&self, page: &CollectionPage, index: usize) -> CollectionAnchor {
        CollectionAnchor::new(
            self.scope.clone(),
            page.items[index].id.clone(),
            page.start + index as u64,
        )
    }
}

#[test]
fn naming_a_scope_or_a_handle_authorizes_nothing() {
    let f = Fixture::new(&["a"]);
    assert_eq!(f.client.open(f.query()), Err(Error::Denied));
    let grant = f.grant();
    let opened = f.client.open(f.query()).unwrap();
    let other = f.registry.client();
    assert_eq!(other.open(f.query()), Err(Error::Denied));
    assert_eq!(
        other.page(&opened.handle, opened.revision, 0, 1),
        Err(Error::Stale)
    );
    assert_eq!(other.close(&opened.handle), Err(Error::Stale));
    let mut elsewhere = f.query();
    elsewhere.scope.collection = CollectionId::new("another").unwrap();
    assert_eq!(f.client.open(elsewhere), Err(Error::Denied));
    // A grant cannot be moved to a client of another registry.
    let foreign = CollectionRegistry::new().client();
    assert!(matches!(
        f.registry
            .grant(&foreign, f.scope.clone(), CollectionAccess::default()),
        Err(Error::Denied)
    ));
    drop(grant);
    assert_eq!(f.client.current(&opened.handle), Err(Error::Stale));
    assert_eq!(f.client.open(f.query()), Err(Error::Denied));
}

#[test]
fn search_and_hidden_items_need_their_own_permission() {
    let f = Fixture::new(&["a"]);
    let grant = f.grant();
    let mut search = f.query();
    search.text = "a".into();
    let mut hidden = f.query();
    hidden.hidden = true;
    assert_eq!(f.client.open(search.clone()), Err(Error::Denied));
    assert_eq!(f.client.open(hidden.clone()), Err(Error::Denied));
    drop(grant);
    let _grant = f
        .registry
        .grant(&f.client, f.scope.clone(), CollectionAccess {
            search: true,
            hidden: true,
        })
        .unwrap();
    assert!(f.client.open(search.clone()).is_ok());
    assert!(f.client.open(hidden).is_ok());
    search.text = "x".repeat(MAX_QUERY_BYTES + 1);
    assert_eq!(f.client.open(search.clone()), Err(Error::Invalid));
    search.text = "line\nbreak".into();
    assert_eq!(f.client.open(search), Err(Error::Invalid));
}

#[test]
fn pages_are_bounded_contiguous_and_exact() {
    let names: Vec<_> = (0..600).map(|i| format!("item-{i}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let f = Fixture::new(&names);
    let _grant = f.grant();
    let opened = f.client.open(f.query()).unwrap();
    assert_eq!((opened.revision, opened.total), (1, 600));
    let page = |start, count| f.client.page(&opened.handle, 1, start, count);
    for (start, count) in [
        (0, 0),
        (0, MAX_COLLECTION_PAGE + 1),
        (0, usize::MAX),
        (601, 1),
        (u64::MAX, 1),
    ] {
        assert_eq!(page(start, count), Err(Error::Invalid), "{start} {count}");
    }
    assert!(page(600, 256).unwrap().items.is_empty());
    let mut seen = Vec::new();
    let mut next = Some(0);
    while let Some(start) = next {
        let part = page(start, MAX_COLLECTION_PAGE).unwrap();
        assert!(part.items.len() <= MAX_COLLECTION_PAGE);
        seen.extend(part.items.into_iter().map(|item| item.id.to_string()));
        next = part.next;
    }
    assert_eq!(seen, names);
}

#[test]
fn a_stale_page_is_refused_and_the_anchor_finds_the_moved_object() {
    let f = Fixture::new(&["a", "b", "c"]);
    let _grant = f.grant();
    let opened = f.client.open(f.query()).unwrap();
    let first = f.client.page(&opened.handle, 1, 0, 3).unwrap();
    let anchor = f.anchor(&first, 1);
    // Insert before it, and reorder.
    f.set(Ok(rows(&["c", "new", "a", "b"])));
    // Refused before anything refreshed, and after.
    assert_eq!(f.client.page(&opened.handle, 1, 0, 3), Err(Error::Stale));
    assert_eq!(f.client.seek(&opened.handle, 1, &anchor), Err(Error::Stale));
    let now = f.client.current(&opened.handle).unwrap();
    assert_eq!((now.revision, now.total), (2, 4));
    assert_eq!(f.client.page(&opened.handle, 1, 0, 3), Err(Error::Stale));
    assert_eq!(f.client.seek(&opened.handle, 2, &anchor), Ok(Some(3)));
    // Replaced: its old position holds another object, which is never offered.
    f.set(Ok(rows(&["c", "new", "a", "b2"])));
    let now = f.client.current(&opened.handle).unwrap();
    assert_eq!(
        f.client.seek(&opened.handle, now.revision, &anchor),
        Ok(None)
    );
}

#[test]
fn an_anchor_survives_a_restart_but_needs_a_new_grant() {
    let f = Fixture::new(&["a", "b"]);
    let grant = f.grant();
    let opened = f.client.open(f.query()).unwrap();
    let anchor = f.anchor(&f.client.page(&opened.handle, 1, 0, 2).unwrap(), 1);
    let saved = serde_json::to_string(&anchor).unwrap();
    drop((grant, f));
    let restored: CollectionAnchor = serde_json::from_str(&saved).unwrap();
    assert_eq!(restored, anchor);
    let f = Fixture::new(&["new", "a", "b"]);
    assert_eq!(f.client.open(f.query()), Err(Error::Denied));
    let _grant = f.grant();
    let opened = f.client.open(f.query()).unwrap();
    assert_eq!(f.client.seek(&opened.handle, 1, &restored), Ok(Some(2)));
    let mut future = restored.clone();
    future.version += 1;
    assert_eq!(
        f.client.seek(&opened.handle, 1, &future),
        Err(Error::Unsupported)
    );
    let mut elsewhere = restored;
    elsewhere.scope.collection = CollectionId::new("another").unwrap();
    assert_eq!(
        f.client.seek(&opened.handle, 1, &elsewhere),
        Err(Error::Invalid)
    );
    let with_path = saved.replacen('{', "{\"path\":\"/etc\",", 1);
    assert!(serde_json::from_str::<CollectionAnchor>(&with_path).is_err());
}

#[test]
fn events_coalesce_and_report_gaps() {
    let f = Fixture::new(&["a"]);
    let _grant = f.grant();
    let opened = f.client.open(f.query()).unwrap();
    assert!(matches!(
        f.client.watch(&opened.handle, 2),
        Err(Error::Invalid)
    ));
    let mut watch = f.client.watch(&opened.handle, 1).unwrap();
    assert_eq!(watch.try_recv(), Ok(None));
    f.set(Ok(rows(&["a", "b"])));
    let event = watch.recv().unwrap();
    assert_eq!((event.revision, event.total, event.gap), (2, 2, false));
    // Two changes arrive as one event that admits it.
    f.set(Ok(rows(&["b"])));
    f.set(Ok(rows(&["c"])));
    let event = watch.recv().unwrap();
    assert_eq!((event.revision, event.gap), (3, true));
    // So does one the owner could not observe properly.
    *f.contents.lock().unwrap() = Ok(rows(&["d"]));
    f.lease.changed(&f.scope.collection, true);
    assert!(watch.recv().unwrap().gap);
    // A report without a change wakes nobody, even with events lost.
    f.lease.changed(&f.scope.collection, true);
    assert_eq!(watch.try_recv(), Ok(None));
    f.set(Ok(rows(&["e"])));
    assert!(!watch.recv().unwrap().gap);
    // A late subscriber learns it skipped revisions.
    let mut late = f.client.watch(&opened.handle, 1).unwrap();
    assert!(late.recv().unwrap().gap);
}

#[test]
fn an_unreadable_collection_serves_no_old_rows_and_recovers() {
    let f = Fixture::new(&["a"]);
    let _grant = f.grant();
    let opened = f.client.open(f.query()).unwrap();
    let mut watch = f.client.watch(&opened.handle, 1).unwrap();
    f.set(Err(Error::Unavailable));
    assert_eq!(watch.recv(), Err(Error::Unavailable));
    assert_eq!(
        f.client.page(&opened.handle, 1, 0, 1),
        Err(Error::Unavailable)
    );
    let (tx, rx) = mpsc::channel();
    let waiting = thread::spawn(move || tx.send(watch.recv()).unwrap());
    // The same failure is not delivered in a loop.
    assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    f.set(Ok(rows(&["a"])));
    let event = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert!(event.gap);
    waiting.join().unwrap();
}

/// Block a watch on a thread, do `act`, and return what the watch got.
fn interrupted(f: &Fixture, act: impl FnOnce()) -> Result<(), Error> {
    let opened = f.client.open(f.query()).unwrap();
    let mut watch = f.client.watch(&opened.handle, 1).unwrap();
    let (tx, rx) = mpsc::channel();
    let waiting = thread::spawn(move || tx.send(watch.recv().map(|_| ())).unwrap());
    assert!(rx.recv_timeout(Duration::from_millis(20)).is_err());
    act();
    let result = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    waiting.join().unwrap();
    assert_eq!(f.client.page(&opened.handle, 1, 0, 1), Err(Error::Stale));
    result
}

#[test]
fn revoking_withdrawing_and_disconnecting_wake_a_blocked_watch() {
    let f = Fixture::new(&["a"]);
    let grant = f.grant();
    assert_eq!(interrupted(&f, || drop(grant)), Err(Error::Denied));
    let _grant = f.grant();
    assert_eq!(
        interrupted(&f, || f.lease.withdraw(&f.scope.collection)),
        Err(Error::Unavailable)
    );
    // Another collection of the same owner is unaffected.
    let opened = f.client.open(f.query()).unwrap();
    f.lease.withdraw(&CollectionId::new("another").unwrap());
    assert!(f.client.current(&opened.handle).is_ok());
    let (client, query) = (f.client.clone(), f.query());
    drop(f);
    assert_eq!(client.current(&opened.handle), Err(Error::Stale));
    assert_eq!(client.open(query), Err(Error::Unavailable));
}

#[test]
fn closing_and_cancelling_release_the_worker_and_the_slot() {
    let f = Fixture::new(&["a"]);
    let _grant = f.grant();
    let mut handles: Vec<_> = (0..MAX_COLLECTION_HANDLES)
        .map(|_| f.client.open(f.query()).unwrap().handle)
        .collect();
    assert_eq!(f.client.open(f.query()), Err(Error::Busy));
    let closed = handles.pop().unwrap();
    let mut watch = f.client.watch(&closed, 1).unwrap();
    let waiting = thread::spawn(move || watch.recv());
    f.client.close(&closed).unwrap();
    assert_eq!(waiting.join().unwrap(), Err(Error::Stale));
    assert_eq!(f.client.close(&closed), Err(Error::Stale));
    let reopened = f.client.open(f.query()).unwrap().handle;

    let mut watch = f.client.watch(&reopened, 1).unwrap();
    let canceller = watch.canceller();
    let waiting = thread::spawn(move || watch.recv());
    canceller.cancel();
    assert_eq!(waiting.join().unwrap(), Err(Error::Unavailable));
    // Cancelling one watch leaves the handle open.
    assert!(f.client.page(&reopened, 1, 0, 1).is_ok());
}

/// An owner whose grant disappears while it is still reading.
struct Revoked(Mutex<Option<CollectionGrant>>, Contents);
impl CollectionSource for Revoked {
    fn open(
        &self,
        _: &CollectionQuery,
        _: CollectionAccess,
    ) -> Result<Box<dyn CollectionProjection>, Error> {
        drop(self.0.lock().unwrap().take());
        Ok(Box::new(View(self.1.clone())))
    }
}

#[test]
fn a_grant_revoked_during_open_leaves_no_handle() {
    let registry = CollectionRegistry::new();
    let client = registry.client();
    let source = Arc::new(Revoked(
        Mutex::default(),
        Arc::new(Mutex::new(Ok(rows(&["a"])))),
    ));
    let lease = registry
        .register(
            HostId::new("host").unwrap(),
            ProviderId::new("memory").unwrap(),
            source.clone(),
        )
        .unwrap();
    let scope = lease.scope(CollectionId::new("folder").unwrap());
    let grant = registry
        .grant(&client, scope.clone(), CollectionAccess::default())
        .unwrap();
    *source.0.lock().unwrap() = Some(grant);
    assert_eq!(client.open(CollectionQuery::all(scope)), Err(Error::Denied));
}

#[test]
fn counters_cross_the_wire_as_decimal_strings() {
    let f = Fixture::new(&["a", "b"]);
    let _grant = f.grant();
    let opened = f.client.open(f.query()).unwrap();
    let page = f.client.page(&opened.handle, 1, 0, 1).unwrap();
    let wire = serde_json::to_value(&page).unwrap();
    assert_eq!(wire["revision"], "1");
    assert_eq!(wire["next"], "1");
    assert_eq!(
        serde_json::from_value::<CollectionPage>(wire).unwrap(),
        page
    );
    let last = f.client.page(&opened.handle, 1, 1, 1).unwrap();
    let wire = serde_json::to_value(&last).unwrap();
    assert!(wire["next"].is_null());
    assert_eq!(
        serde_json::from_value::<CollectionPage>(wire).unwrap(),
        last
    );
}

#[test]
fn restore_a_selection_by_identity_under_a_fresh_grant() {
    use moonframe_desktop::{
        Checkpoint, EntryId, ProviderEntry, SessionFile, SessionPolicy, ViewEntry, ViewSchema,
    };
    let folder = Fixture::new(&["pacific", "delta"]);
    let grant = folder.grant();
    let mut query = folder.query();
    let current = folder.client.open(query.clone()).unwrap();
    let first = folder
        .client
        .page(&current.handle, current.revision, 0, 1)
        .unwrap();
    let anchor = folder.anchor(&first, 0);
    let mut checkpoint = Checkpoint::new();
    checkpoint.providers.push(ProviderEntry {
        origin: folder.scope.origin.clone(),
        provider: folder.scope.provider.clone(),
    });
    let schema = ViewSchema::new("cabinet", 1).unwrap();
    checkpoint.views.push(ViewEntry {
        id: EntryId::random(),
        component: schema.component.clone(),
        version: 1,
        document: None,
        anchors: vec![],
        selected: None,
        position: Some(anchor),
        state: Default::default(),
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    let mut policy = SessionPolicy::new();
    policy.allow_view(schema.clone().anchors()).unwrap();
    let save = |p: &SessionPolicy| SessionFile::new(&path, p.clone()).save(0, checkpoint.clone());
    assert_eq!(save(&policy), Err(Error::Denied));
    policy.allow_provider(folder.scope.origin.clone(), folder.scope.provider.clone());
    let mut wrong = SessionPolicy::new();
    wrong.allow_provider(folder.scope.origin.clone(), folder.scope.provider.clone());
    wrong.allow_view(schema).unwrap();
    assert_eq!(save(&wrong), Err(Error::Denied));
    let mut invalid = checkpoint.clone();
    invalid.views[0].position.as_mut().unwrap().version = u16::MAX;
    assert_eq!(
        SessionFile::new(&path, policy.clone()).save(0, invalid),
        Err(Error::Unsupported)
    );
    assert_eq!(save(&policy), Ok(1));
    let bytes = std::fs::read_to_string(&path).unwrap();
    assert!(!bytes.contains(current.handle.as_str()));
    assert!(!bytes.contains("PACIFIC")); // the display label
    drop(grant);

    // New caller, new listing, different row. Loading a checkpoint grants nothing.
    let loaded = SessionFile::new(path, policy).load().unwrap().unwrap();
    let view = &loaded.views[0];
    folder.set(Ok(rows(&["echo", "delta", "pacific"])));
    let client = folder.registry.client();
    assert_eq!(client.open(query.clone()).unwrap_err(), Error::Denied);
    let _access = folder
        .registry
        .grant(&client, folder.scope.clone(), CollectionAccess::default())
        .unwrap();
    let fresh = client.open(query.clone()).unwrap();
    assert_eq!(view.seek_selection(&client, &fresh), Ok(Some(2)));
    query.text = "p".into();
    assert_eq!(client.open(query).unwrap_err(), Error::Denied);
    // Replacing an item never selects its successor at the old offset.
    folder.set(Ok(rows(&["echo", "delta", "replacement"])));
    let newer = client.current(&fresh.handle).unwrap();
    assert_eq!(view.seek_selection(&client, &fresh), Err(Error::Stale));
    assert_eq!(view.seek_selection(&client, &newer), Ok(None));
}

#[test]
fn a_view_reads_one_revision_while_the_owner_keeps_changing() {
    let f = Fixture::new(&["a", "b"]);
    let grant = f.grant();
    let opened = f.client.open(f.query()).unwrap();
    let view = f.client.latest(&opened.handle).unwrap();
    let anchor = f.anchor(&view.page(0, 2).unwrap(), 1);
    f.set(Ok(rows(&["new", "b", "a"])));
    // The exact-revision call refuses. The view still agrees with itself.
    assert_eq!(f.client.page(&opened.handle, 1, 0, 2), Err(Error::Stale));
    assert_eq!(view.page(1, 1).unwrap().items[0].id, anchor.item);
    assert_eq!(view.seek(&anchor), Ok(Some(1)));
    assert_eq!(view.state().total, 2);
    assert_eq!(view.page(0, MAX_COLLECTION_PAGE + 1), Err(Error::Invalid));
    assert_eq!(view.page(3, 1), Err(Error::Invalid));
    let next = f.client.latest(&opened.handle).unwrap();
    assert_eq!(next.state().revision, 2);
    drop(grant);
    for view in [view, next] {
        assert_eq!(view.page(0, 1), Err(Error::Denied));
        assert_eq!(view.seek(&anchor), Err(Error::Denied));
    }
}
