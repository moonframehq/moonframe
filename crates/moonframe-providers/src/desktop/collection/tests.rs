//! Races and failures, provoked from inside the owner's own callbacks or by
//! calling the watch's step directly. No test waits for a thread or a clock.
#![allow(clippy::unwrap_used)]
use {
    super::{CollectionProvider, Job, Model, PAGE, changed, lock, open},
    crate::{
        Event,
        native::{Handle, Native as _},
    },
    moonframe_core::Data,
    moonframe_desktop::{
        CollectionAccess, CollectionClient, CollectionGrant, CollectionHandle, CollectionId,
        CollectionItem, CollectionLease, CollectionProjection, CollectionQuery, CollectionRegistry,
        CollectionSnapshot, CollectionSource, Error, HostId, ItemId, Kind, MAX_COLLECTION_HANDLES,
        ProviderId,
    },
    std::{
        io,
        sync::{
            Arc, Mutex, OnceLock,
            atomic::{AtomicUsize, Ordering},
        },
    },
};

type Hook = Box<dyn FnMut(&Owner) + Send>;

#[derive(Default)]
struct Owner {
    rows: Mutex<Arc<Vec<String>>>,
    failed: Mutex<Option<Error>>,
    lease: OnceLock<CollectionLease>,
    /// Runs while an item is built, between the reads of one load.
    during_item: Mutex<Option<Hook>>,
    /// Runs at the end of a projection.
    during_refresh: Mutex<Option<Hook>>,
    items: AtomicUsize,
}

fn run(owner: &Owner, hook: &Mutex<Option<Hook>>) {
    // Taken out while it runs, so that it can do anything to the owner.
    let taken = hook.lock().unwrap().take();
    if let Some(mut act) = taken {
        act(owner);
        hook.lock().unwrap().get_or_insert(act);
    }
}

impl Owner {
    fn notify(&self) {
        let id = CollectionId::new("folder").unwrap();
        self.lease.get().unwrap().changed(&id, false);
    }

    fn set(&self, rows: Vec<String>) {
        *self.rows.lock().unwrap() = Arc::new(rows);
        self.notify();
    }

    fn fail(&self, code: Option<Error>) {
        *self.failed.lock().unwrap() = code;
        self.notify();
    }
}

struct Source(Arc<Owner>);
struct Projection(Arc<Owner>, Option<Arc<Rows>>);
struct Rows(Arc<Owner>, Arc<Vec<String>>);

impl CollectionSource for Source {
    fn open(
        &self,
        _: &CollectionQuery,
        _: CollectionAccess,
    ) -> Result<Box<dyn CollectionProjection>, Error> {
        Ok(Box::new(Projection(self.0.clone(), None)))
    }
}

impl CollectionProjection for Projection {
    fn refresh(&mut self) -> Result<Arc<dyn CollectionSnapshot>, Error> {
        if let Some(code) = *self.0.failed.lock().unwrap() {
            return Err(code);
        }
        let rows = self.0.rows.lock().unwrap().clone();
        run(&self.0, &self.0.during_refresh);
        let last = match &self.1 {
            Some(last) if last.1 == rows => last.clone(),
            _ => Arc::new(Rows(self.0.clone(), rows)),
        };
        self.1 = Some(last.clone());
        Ok(last)
    }
}

impl CollectionSnapshot for Rows {
    fn len(&self) -> usize {
        self.1.len()
    }

    fn item(&self, index: usize) -> Option<CollectionItem> {
        self.0.items.fetch_add(1, Ordering::Relaxed);
        run(&self.0, &self.0.during_item);
        let label = self.1.get(index)?.clone();
        Some(CollectionItem {
            id: ItemId::new(label.clone()).unwrap(),
            kind: Kind::text(),
            label,
            size: None,
            modified: None,
        })
    }

    fn find(&self, id: &ItemId) -> Option<usize> {
        self.1.iter().position(|row| row == id.as_str())
    }
}

struct Fixture {
    owner: Arc<Owner>,
    registry: CollectionRegistry,
    client: CollectionClient,
    query: CollectionQuery,
    grant: Option<CollectionGrant>,
    list: CollectionProvider,
    host: Handle,
    published: Arc<Mutex<Vec<Data>>>,
}

fn names(prefix: &str, count: u64) -> Vec<String> {
    (0..count).map(|i| format!("{prefix}-{i}")).collect()
}

/// The watch's thread is never started: tests take its steps themselves.
fn idle(job: Job) -> io::Result<()> {
    drop(job);
    Ok(())
}

impl Fixture {
    fn new(rows: Vec<String>) -> Self {
        let owner = Arc::new(Owner::default());
        *owner.rows.lock().unwrap() = Arc::new(rows);
        let registry = CollectionRegistry::new();
        let lease = registry
            .register(
                HostId::new("host").unwrap(),
                ProviderId::new("memory").unwrap(),
                Arc::new(Source(owner.clone())),
            )
            .unwrap();
        let scope = lease.scope(CollectionId::new("folder").unwrap());
        assert!(owner.lease.set(lease).is_ok());
        let client = registry.client();
        let grant = registry
            .grant(&client, scope.clone(), CollectionAccess::default())
            .unwrap();
        let query = CollectionQuery::all(scope);
        let published: Arc<Mutex<Vec<Data>>> = Arc::default();
        let sink = published.clone();
        let host = Handle::new(
            "list",
            std::path::Path::new("/"),
            Data::Nil,
            Arc::new(move |event| {
                if let Event::Published { data, .. } = event {
                    sink.lock().unwrap().push(data);
                }
            }),
        );
        Self {
            list: CollectionProvider::new(client.clone(), query.clone(), "main"),
            owner,
            registry,
            client,
            query,
            grant: Some(grant),
            host,
            published,
        }
    }

    fn open(&self) {
        open(&self.list.model, &self.host, idle);
    }

    fn handle(&self) -> CollectionHandle {
        let model: &Model = &lock(&self.list.model);
        model.open.as_ref().unwrap().handle.clone()
    }

    /// What the watch's thread does for an event.
    fn event(&self, event: Result<(), Error>) -> bool {
        let weak = Arc::downgrade(&self.list.model);
        changed(&weak, &self.handle(), event, &self.host)
    }

    fn last(&self) -> Data {
        self.published.lock().unwrap().last().unwrap().clone()
    }

    fn send(&mut self, message: Data) {
        self.list.receive(&self.host, "main", message);
    }

    fn select(&mut self, shown: &Data, row: i64) {
        let revision = shown.get("revision").unwrap().clone();
        self.send(Data::map([("select", row.into()), ("revision", revision)]));
    }

    fn show(&mut self, shown: &Data, first: i64, last: i64) {
        let revision = shown.get("revision").unwrap().clone();
        self.send(Data::map([(
            "show",
            Data::map([
                ("first", first.into()),
                ("last", last.into()),
                ("revision", revision),
            ]),
        )]));
    }

    /// Every slot but `free` is taken, so one leaked handle is an error.
    fn fill(&self, free: usize) -> Vec<CollectionHandle> {
        (free..MAX_COLLECTION_HANDLES)
            .map(|_| self.client.open(self.query.clone()).unwrap().handle)
            .collect()
    }

    fn free_slots(&self) -> usize {
        let mut taken = Vec::new();
        while let Ok(state) = self.client.open(self.query.clone()) {
            taken.push(state.handle);
        }
        for handle in &taken {
            self.client.close(handle).unwrap();
        }
        taken.len()
    }
}

fn label(data: &Data, row: usize) -> Option<String> {
    let Some(Data::VirtualList(rows)) = data.get("entries") else {
        panic!("not virtual")
    };
    rows.field(row - 1, "label")?.as_str().map(str::to_owned)
}

fn text(data: &Data, key: &str) -> Option<String> {
    data.get(key).and_then(Data::as_str).map(str::to_owned)
}

fn number(data: &Data, key: &str) -> Option<i64> {
    data.get(key).and_then(Data::as_i64)
}

#[test]
fn reports_without_a_change_cannot_strand_a_load() {
    let mut f = Fixture::new(names("old", 3 * PAGE));
    f.open();
    let shown = f.last();
    // The owner reports something between any two reads, forever. It never
    // becomes a revision, so no event would bring the rows later.
    *f.owner.during_item.lock().unwrap() = Some(Box::new(Owner::notify));
    let before = f.owner.items.load(Ordering::Relaxed);
    f.show(&shown, PAGE as i64 + 10, 2 * PAGE as i64 + 10);
    let scrolled = f.last();
    assert_eq!(label(&scrolled, PAGE as usize + 1).unwrap(), "old-256");
    assert_eq!(label(&scrolled, 2 * PAGE as usize + 1).unwrap(), "old-512");
    assert_eq!(text(&scrolled, "revision"), text(&shown, "revision"));
    // Two pages were wanted and each item was read once.
    let read = f.owner.items.load(Ordering::Relaxed) - before;
    assert_eq!(read as u64, 2 * PAGE);
}

#[test]
fn a_change_between_two_pages_never_mixes_revisions() {
    let mut f = Fixture::new(names("old", 2 * PAGE));
    f.open();
    let shown = f.last();
    let mut once = Some(names("new", 2 * PAGE));
    *f.owner.during_item.lock().unwrap() = Some(Box::new(move |owner| {
        if let Some(rows) = once.take() {
            owner.set(rows);
        }
    }));
    f.owner.set(names("mid", 2 * PAGE));
    f.show(&shown, 1, 2 * PAGE as i64);
    let mid = f.last();
    assert_eq!(label(&mid, 1).unwrap(), "mid-0");
    assert_eq!(label(&mid, PAGE as usize + 1).unwrap(), "mid-256");
    assert_ne!(text(&mid, "revision"), text(&shown, "revision"));
    // A click on the rows before that is ignored, not applied to these.
    f.select(&shown, 1);
    assert_eq!(number(&f.last(), "selected"), None);
    assert!(f.event(Ok(())));
    let new = f.last();
    assert_eq!(label(&new, 1).unwrap(), "new-0");
    assert_eq!(label(&new, PAGE as usize + 1).unwrap(), "new-256");
    assert_ne!(text(&new, "revision"), text(&mid, "revision"));
}

#[test]
fn a_failed_load_changes_nothing_it_cannot_complete() {
    let mut f = Fixture::new(names("old", 2 * PAGE));
    f.open();
    let shown = f.last();
    f.select(&shown, 2);
    let selected = f.last();
    // The grant goes away after the first new page was read.
    let mut grant = f.grant.take();
    let mut left = PAGE as usize;
    *f.owner.during_item.lock().unwrap() = Some(Box::new(move |_| {
        left -= 1;
        if left == 0 {
            drop(grant.take());
        }
    }));
    f.owner.set(names("new", 2 * PAGE));
    let handle = f.handle();
    {
        let mut model = lock(&f.list.model);
        let before = (model.revision, model.version, model.sequence);
        model.shown = (0, 1);
        let view = f.client.latest(&handle).unwrap();
        assert_eq!(model.load(&view), Err(Error::Denied));
        assert_eq!((model.revision, model.version, model.sequence), before);
        assert_eq!((model.selected, model.lost), (Some(1), false));
        assert_eq!(model.pages[&0][0].label, "old-0");
        model.publish(&f.host);
    }
    assert_eq!(f.last(), selected);
    assert!(!f.event(Err(Error::Denied)));
    assert_eq!(text(&f.last(), "code").unwrap(), "denied");
    assert_eq!(number(&f.last(), "total"), Some(0));
}

#[test]
fn an_event_for_rows_already_shown_does_not_redraw() {
    let f = Fixture::new(names("old", 3));
    f.open();
    let count = f.published.lock().unwrap().len();
    assert!(f.event(Ok(())));
    assert_eq!(f.published.lock().unwrap().len(), count);
}

#[test]
fn a_watch_that_cannot_start_gives_its_handle_back() {
    let f = Fixture::new(names("old", 3));
    let _others = f.fill(1);
    // Readable when the query opens, unreadable when its watch begins.
    let hook = || -> Hook { Box::new(|owner: &Owner| owner.fail(Some(Error::Unavailable))) };
    for _ in 0..3 {
        *f.owner.failed.lock().unwrap() = None;
        *f.owner.during_refresh.lock().unwrap() = Some(hook());
        f.open();
        assert_eq!(text(&f.last(), "code").unwrap(), "unavailable");
        assert!(lock(&f.list.model).open.is_none());
    }
    *f.owner.during_refresh.lock().unwrap() = None;
    *f.owner.failed.lock().unwrap() = None;
    assert_eq!(f.free_slots(), 1);
    f.open();
    assert_eq!(text(&f.last(), "state").unwrap(), "ready");
    assert_eq!(f.free_slots(), 0);
}

#[test]
fn a_thread_that_cannot_start_gives_its_handle_back() {
    let f = Fixture::new(names("old", 3));
    let _others = f.fill(1);
    for _ in 0..3 {
        open(&f.list.model, &f.host, |_| {
            Err(io::Error::other("no threads"))
        });
        assert_eq!(text(&f.last(), "code").unwrap(), "unavailable");
        assert_eq!(number(&f.last(), "total"), Some(0));
        assert_eq!(f.free_slots(), 1);
    }
    f.open();
    assert_eq!(number(&f.last(), "total"), Some(3));
}

#[test]
fn reopening_at_the_limit_and_dropping_release_the_slot() {
    let f = Fixture::new(names("old", 3));
    let _others = f.fill(1);
    f.open();
    f.open();
    assert_eq!(text(&f.last(), "state").unwrap(), "ready");
    let Fixture {
        list,
        client,
        query,
        registry: _registry,
        grant: _grant,
        owner: _owner,
        ..
    } = f;
    assert_eq!(client.open(query.clone()), Err(Error::Busy));
    drop(list);
    assert!(client.open(query).is_ok());
}

#[test]
fn an_owner_failure_empties_the_list_and_recovery_finds_the_selection() {
    let mut f = Fixture::new(names("old", 3));
    f.open();
    let shown = f.last();
    f.select(&shown, 3);
    f.owner.fail(Some(Error::Unavailable));
    assert!(f.event(Err(Error::Unavailable)));
    assert_eq!(number(&f.last(), "total"), Some(0));
    assert_eq!(number(&f.last(), "selected"), None);
    f.owner.rows.lock().unwrap().clone_from(&Arc::new(vec![
        "new".into(),
        "old-0".into(),
        "old-1".into(),
        "old-2".into(),
    ]));
    f.owner.fail(None);
    assert!(f.event(Ok(())));
    assert_eq!(text(&f.last(), "state").unwrap(), "ready");
    assert_eq!(number(&f.last(), "selected"), Some(4));
}

#[test]
fn a_click_from_before_a_reopen_selects_nothing() {
    let mut f = Fixture::new(names("old", 3));
    f.open();
    let shown = f.last();
    // The registry counts from 1 again for the new handle.
    *f.owner.rows.lock().unwrap() = Arc::new(names("new", 3));
    f.open();
    let reopened = f.last();
    assert_eq!(label(&reopened, 1).unwrap(), "new-0");
    assert_ne!(text(&reopened, "revision"), text(&shown, "revision"));
    f.select(&shown, 1);
    assert_eq!(number(&f.last(), "selected"), None);
    f.select(&reopened, 1);
    assert_eq!(text(&f.last(), "item").unwrap(), "new-0");
}
