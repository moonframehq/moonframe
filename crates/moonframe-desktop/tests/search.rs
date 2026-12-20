//! Exercise the public search API using real runtime, shelf, grants and handles.
#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::*,
    std::{
        collections::BTreeMap,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    },
};

fn runtime() -> DesktopRuntime {
    DesktopRuntime::new(AppPolicy::trusted_children())
}

fn app(name: &str) -> AppDescriptor {
    AppDescriptor {
        app: AppId::new(name).unwrap(),
        title: "Pacific Studio".into(),
        commands: vec![CommandSpec::play_wav()],
    }
}

fn projection(id: usize, label: &str) -> SearchEntry<usize> {
    SearchEntry {
        id,
        kind: SearchKind::Command,
        label: label.into(),
        source: "Audio".into(),
    }
}

#[test]
fn overlapping_word_matches_beat_earlier_substrings_before_truncation() {
    for (text, plain, better) in [
        ("foo-foo", "xfoo-foo", "xfoo-foo-foo"),
        ("é—é", "xé—é", "xé—é—é"),
    ] {
        let entries = [projection(0, plain), projection(1, better)];
        assert_eq!(search_projection(&entries, text, 1).unwrap()[0].id, 1);
    }
}

#[test]
fn ranks_labels_before_provenance_with_stable_ties_and_unicode() {
    let mut entries = vec![
        projection(0, "Replay"),
        projection(1, "Play now"),
        projection(2, "Audio PLAY"),
        projection(3, "play"),
        projection(4, "Play later"),
        projection(5, "Écouter"),
    ];
    entries[5].source = "Play".into();
    let ids = |text, limit| {
        search_projection(&entries, text, limit)
            .unwrap()
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(" pLaY ", 10), [3, 1, 4, 2, 0, 5]);
    assert_eq!(ids("play", 2), [3, 1]);
    assert_eq!(ids("  ", 3), [0, 1, 2]);
    assert_eq!(ids("éc", 1), [5]);
    assert!(ids("absent", 10).is_empty());
}

#[test]
fn projection_rejects_invalid_or_ambiguous_input_even_below_cutoff() {
    let entries = [projection(1, "A"), projection(1, "B")];
    assert_eq!(search_projection(&entries, "A", 1), Err(Error::Conflict));
    assert_eq!(
        search_projection(&vec![projection(1, "A"); MAX_SEARCH_ENTRIES + 1], "", 1),
        Err(Error::TooLarge)
    );
    for label in [" ", "a\nb", &"X".repeat(129)] {
        assert_eq!(
            search_projection(&[projection(1, label)], "", 1),
            Err(Error::Invalid)
        );
    }
    let rt = runtime();
    let search = DesktopSearch::new(&rt);
    for (text, limit) in [
        ("", 0),
        ("", MAX_SEARCH_RESULTS + 1),
        ("\0", 1),
        (&"x".repeat(MAX_QUERY_BYTES + 1), 1),
    ] {
        assert_eq!(search.query(&rt, text, limit), Err(Error::Invalid));
        assert_eq!(
            search_projection::<usize>(&[], text, limit),
            Err(Error::Invalid)
        );
    }
}

#[test]
fn applications_are_explicit_and_bound_to_the_admitted_installation() {
    let mut rt = runtime();
    let a = app("studio");
    let b = app("alternate");
    let mut search = DesktopSearch::new(&rt);
    assert_eq!(search.add_application(&rt, &a.app), Err(Error::Denied));
    rt.install(AppIdentity::TrustedChild, a.clone()).unwrap();
    rt.install(AppIdentity::TrustedChild, b).unwrap();
    assert!(search.query(&rt, "", 5).unwrap().is_empty());
    search.add_application(&rt, &a.app).unwrap();
    assert_eq!(search.add_application(&rt, &a.app), Err(Error::Conflict));
    let rows = search.query(&rt, "studio", 5).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source, "studio");
    assert_eq!(rows[0].kind, SearchKind::Application);
    search.recheck(&rt, &rows[0]).unwrap();
    let mut forged = rows[0].clone();
    forged.label = "Open system settings".into();
    assert!(search.recheck(&rt, &forged).is_err());
    let mut other = runtime();
    other.install(AppIdentity::TrustedChild, a.clone()).unwrap();
    let mut replacement = DesktopSearch::new(&other);
    replacement.add_application(&other, &a.app).unwrap();
    assert!(replacement.recheck(&other, &rows[0]).is_err());
    assert_eq!(search.query(&other, "", 1), Err(Error::Denied));
    rt.shutdown();
    assert_eq!(search.query(&rt, "", 1), Err(Error::Unavailable));
    assert!(search.recheck(&rt, &rows[0]).is_err());
}

struct Sink;
impl CommandHandler for Sink {
    fn start(&self, _: AdmittedInput, op: Reporter) -> Result<(), Error> {
        op.running();
        op.complete();
        Ok(())
    }
}

fn handlers() -> BTreeMap<CommandId, Arc<dyn CommandHandler>> {
    BTreeMap::from([(
        CommandSpec::play_wav().id,
        Arc::new(Sink) as Arc<dyn CommandHandler>,
    )])
}

type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

#[derive(Default)]
struct Owner {
    hook: Hook,
    calls: AtomicUsize,
    failure: Mutex<Option<Error>>,
}

impl ShelfOwner for Owner {
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if let Some(hook) = self.hook.lock().unwrap().take() {
            hook();
        }
        if let Some(error) = *self.failure.lock().unwrap() {
            return Err(error);
        }
        Ok(Resolution::Ready(self.relink(staged, None)?))
    }

    fn relink(
        &self,
        staged: &ObjectRef,
        hint: Option<&ObjectRef>,
    ) -> Result<ResolvedObject, Error> {
        Ok(ResolvedObject {
            object: hint.unwrap_or(staged).clone(),
            description: Description::wav("Pacific"),
            source: Arc::new(BytesSource::wav("Pacific", vec![1]).unwrap()),
        })
    }
}

fn staged(rt: &mut DesktopRuntime) -> (ShelfItem, Arc<Owner>) {
    let owner = Arc::new(Owner::default());
    let object = ObjectRef::wav("studio", "recorder", "1").unwrap();
    rt.register_owner(
        object.origin.clone(),
        object.provider.clone(),
        owner.clone(),
    )
    .unwrap();
    (
        rt.shelf()
            .stage(object, Description::wav("Pacific"), None)
            .unwrap(),
        owner,
    )
}

#[test]
fn shelf_relink_even_to_identical_metadata_cannot_revive_a_row() {
    let mut rt = runtime();
    let (item, owner) = staged(&mut rt);
    let mut search = DesktopSearch::new(&rt);
    search.add_object(&rt, &item).unwrap();
    assert!(search.query(&rt, "zzz", 1).unwrap().is_empty());
    assert_eq!(owner.calls.load(Ordering::Relaxed), 0);
    let shown = search.query(&rt, "Pacific", 1).unwrap().remove(0);
    assert_eq!(shown.source, "recorder");
    assert_eq!(shown, search.query(&rt, "", 1).unwrap()[0]);
    search.recheck(&rt, &shown).unwrap();
    let relinked = rt.shelf().relink(&item.id, None, None).unwrap();
    assert_eq!(item, relinked);
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
    assert!(search.recheck(&rt, &shown).is_err());
    search.add_object(&rt, &relinked).unwrap();
    let fresh = search.query(&rt, "", 1).unwrap().remove(0);
    assert_ne!(fresh.id, shown.id);
    rt.shelf().revoke(&item.id).unwrap();
    assert!(search.recheck(&rt, &fresh).is_err());
    assert!(search.query(&rt, "", 5).unwrap().is_empty());
}

#[test]
fn reconnect_remove_and_owner_failure_do_not_expose_stale_items() {
    let mut rt = runtime();
    let (item, _) = staged(&mut rt);
    let mut search = DesktopSearch::new(&rt);
    search.add_object(&rt, &item).unwrap();
    let shown = search.query(&rt, "", 1).unwrap().remove(0);
    let object = &item.object;
    rt.unregister_owner(&object.origin, &object.provider)
        .unwrap();
    let owner = Arc::new(Owner::default());
    rt.register_owner(
        object.origin.clone(),
        object.provider.clone(),
        owner.clone(),
    )
    .unwrap();
    assert!(search.recheck(&rt, &shown).is_err());
    assert!(search.query(&rt, "", 5).unwrap().is_empty());
    search.add_object(&rt, &item).unwrap();
    let fresh = search.query(&rt, "", 1).unwrap().remove(0);
    assert_ne!(fresh.id, shown.id);
    *owner.failure.lock().unwrap() = Some(Error::Stale);
    assert!(search.recheck(&rt, &fresh).is_err());
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
    rt.shelf().remove(&item.id).unwrap();
    let replacement = rt
        .shelf()
        .stage(object.clone(), Description::wav("Pacific"), None)
        .unwrap();
    assert_ne!(item.id, replacement.id);
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
}

#[test]
fn approved_shelf_commands_follow_the_exact_grant_selection_and_receiver() {
    let mut rt = runtime();
    let (item, _) = staged(&mut rt);
    let app = app("studio");
    rt.install(AppIdentity::TrustedChild, app.clone()).unwrap();
    let instance = rt.start(&app.app, handlers()).unwrap();
    let Choice::Single(chosen) = rt.choose(&item.id, &CommandSpec::play_wav().id).unwrap() else {
        panic!()
    };
    let target = &chosen.offer.target;
    let client = rt.registry().client();
    let mut search = DesktopSearch::new(&rt);
    assert!(
        search
            .add_command(&rt, &client, target, Some(&item))
            .is_err()
    );
    assert!(client.discover(&item.object).unwrap().is_empty());
    let grant = rt.offer_checked(&client, &item, &chosen).unwrap();
    let alias = rt
        .shelf()
        .stage(item.object.clone(), Description::wav("Pacific"), None)
        .unwrap();
    assert!(
        search
            .add_command(&rt, &client, target, Some(&alias))
            .is_err()
    );
    assert!(search.add_command(&rt, &client, target, None).is_err());
    search
        .add_command(&rt, &client, target, Some(&item))
        .unwrap();
    let first = search.query(&rt, "play", 1).unwrap().remove(0);
    assert_eq!(first.kind, SearchKind::Command);
    search.recheck(&rt, &first).unwrap();
    drop(grant);
    let grant = rt.offer_checked(&client, &item, &chosen).unwrap();
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
    assert!(search.recheck(&rt, &first).is_err());
    search
        .add_command(&rt, &client, target, Some(&item))
        .unwrap();
    let second = search.query(&rt, "", 1).unwrap().remove(0);
    assert_ne!(first.id, second.id);
    rt.shelf().relink(&item.id, None, None).unwrap();
    assert!(search.recheck(&rt, &second).is_err());
    assert!(
        search
            .add_command(&rt, &client, target, Some(&item))
            .is_err()
    );
    drop(grant);
    let _grant = rt.offer_checked(&client, &item, &chosen).unwrap();
    search
        .add_command(&rt, &client, target, Some(&item))
        .unwrap();
    let third = search.query(&rt, "", 1).unwrap().remove(0);
    rt.reload(&instance, handlers()).unwrap();
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
    assert!(search.recheck(&rt, &third).is_err());
}

#[test]
fn commands_are_recipient_bound_enabled_and_single_use() {
    let rt = runtime();
    let mut command = CommandSpec::play_wav();
    command.input = InputSpec::None;
    let registration = rt
        .registry()
        .register("studio", command, Arc::new(Sink))
        .unwrap();
    let target = registration.target();
    let client = rt.registry().client();
    let other = rt.registry().client();
    let _grant = rt.registry().offer_empty(&client, &registration).unwrap();
    let _other = rt.registry().offer_empty(&other, &registration).unwrap();
    let mut search = DesktopSearch::new(&rt);
    search.add_command(&rt, &client, &target, None).unwrap();
    assert_eq!(
        search.add_command(&rt, &other, &target, None),
        Err(Error::Denied)
    );
    assert_eq!(
        search.add_command(&rt, &runtime().registry().client(), &target, None),
        Err(Error::Denied)
    );
    let row = search.query(&rt, "", 1).unwrap().remove(0);
    registration.set_enabled(false);
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
    assert!(search.recheck(&rt, &row).is_err());
    registration.set_enabled(true);
    search.recheck(&rt, &row).unwrap();
    client
        .invoke(Invocation {
            request: RequestId::random(),
            target: target.clone(),
            object: None,
        })
        .unwrap();
    assert!(search.recheck(&rt, &row).is_err());
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
    let mut fresh = DesktopSearch::new(&rt);
    fresh.add_command(&rt, &other, &target, None).unwrap();
    drop(other);
    assert!(fresh.query(&rt, "", 1).unwrap().is_empty());
}

// An owner that can change or withdraw a snapshot during a read. The
// synthetic length lets us prove a bound without allocating the collection.
struct Rows {
    total: usize,
    prefix: &'static str,
    reads: AtomicUsize,
    hook: Hook,
}

impl Rows {
    fn new(prefix: &'static str, total: usize) -> Arc<Self> {
        Arc::new(Self {
            prefix,
            total,
            reads: AtomicUsize::new(0),
            hook: Hook::default(),
        })
    }
}

impl CollectionSnapshot for Rows {
    fn len(&self) -> usize {
        self.total
    }

    fn item(&self, index: usize) -> Option<CollectionItem> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        if let Some(hook) = self.hook.lock().unwrap().take() {
            hook();
        }
        Some(CollectionItem {
            id: ItemId::new(format!("{}{index}", self.prefix)).unwrap(),
            kind: Kind::audio(),
            label: "Pacific".into(),
            size: None,
            modified: None,
        })
    }

    fn find(&self, id: &ItemId) -> Option<usize> {
        let i = id
            .as_str()
            .strip_prefix(self.prefix)?
            .parse::<usize>()
            .ok()?;
        (i < self.total).then_some(i)
    }
}

#[derive(Clone)]
struct Source(Arc<Mutex<Result<Arc<Rows>, Error>>>);

impl CollectionSource for Source {
    fn open(
        &self,
        _: &CollectionQuery,
        _: CollectionAccess,
    ) -> Result<Box<dyn CollectionProjection>, Error> {
        Ok(Box::new(self.clone()))
    }
}

impl CollectionProjection for Source {
    fn refresh(&mut self) -> Result<Arc<dyn CollectionSnapshot>, Error> {
        Ok(self.0.lock().unwrap().clone()?)
    }
}

struct Folder {
    source: Source,
    registry: CollectionRegistry,
    lease: Arc<CollectionLease>,
    scope: CollectionScope,
    client: CollectionClient,
}

impl Folder {
    fn new(rows: Arc<Rows>) -> Self {
        let registry = CollectionRegistry::new();
        let source = Source(Arc::new(Mutex::new(Ok(rows))));
        let lease = Arc::new(
            registry
                .register(
                    HostId::new("studio").unwrap(),
                    ProviderId::new("cabinet").unwrap(),
                    Arc::new(source.clone()),
                )
                .unwrap(),
        );
        let scope = lease.scope(CollectionId::new("recordings").unwrap());
        Self {
            source,
            client: registry.client(),
            registry,
            lease,
            scope,
        }
    }

    fn open(&self, search: bool) -> (CollectionGrant, CollectionHandle) {
        let grant = self
            .registry
            .grant(&self.client, self.scope.clone(), CollectionAccess {
                search,
                hidden: false,
            })
            .unwrap();
        let handle = self
            .client
            .open(CollectionQuery::all(self.scope.clone()))
            .unwrap()
            .handle;
        (grant, handle)
    }

    fn update(&self, rows: Result<Arc<Rows>, Error>) {
        *self.source.0.lock().unwrap() = rows;
        self.lease.changed(&self.scope.collection, true);
    }
}

#[test]
fn listing_is_not_search_and_handles_cannot_cross_sessions() {
    let rt = runtime();
    let rows = Rows::new("a", 1);
    let f = Folder::new(rows.clone());
    let mut search = DesktopSearch::new(&rt);
    let (grant, handle) = f.open(false);
    assert_eq!(
        search.add_collection(&f.client, &handle, 0),
        Err(Error::Denied)
    );
    assert_eq!(rows.reads.load(Ordering::Relaxed), 0);
    drop(grant);
    let (_grant, handle) = f.open(true);
    assert!(
        search
            .add_collection(&f.registry.client(), &handle, 0)
            .is_err()
    );
    search.add_collection(&f.client, &handle, 0).unwrap();
    let other = Folder::new(rows);
    let (_other, another) = other.open(true);
    assert_eq!(
        search.add_collection(&other.client, &another, 0),
        Err(Error::Denied)
    );
    let shown = search.query(&rt, "recordings", 1).unwrap().remove(0);
    drop(f.client);
    assert!(search.query(&rt, "", 5).unwrap().is_empty());
    assert!(search.recheck(&rt, &shown).is_err());
}

#[test]
fn collection_window_and_total_work_are_bounded_before_reading() {
    let rt = runtime();
    let rows = Rows::new("a", 1_000_000);
    let f = Folder::new(rows.clone());
    let (_grant, handle) = f.open(true);
    let mut search = DesktopSearch::new(&rt);
    search.add_collection(&f.client, &handle, 1234).unwrap();
    assert_eq!(
        search.add_collection(&f.client, &handle, 0),
        Err(Error::Conflict)
    );
    let results = search.query(&rt, "pacific", MAX_SEARCH_RESULTS).unwrap();
    assert_eq!(results.len(), MAX_SEARCH_RESULTS);
    assert_eq!(rows.reads.load(Ordering::Relaxed), MAX_COLLECTION_PAGE);
    assert!(
        matches!(&results[0].id, SearchId::Collection { item, .. } if item.as_str() == "a1234")
    );
    search.recheck(&rt, &results[0]).unwrap();
    let mut forged = results[0].clone();
    if let SearchId::Collection { item, .. } = &mut forged.id {
        *item = ItemId::new("a1233").unwrap();
    }
    assert!(search.recheck(&rt, &forged).is_err());
    for _ in 1..MAX_SEARCH_ENTRIES / MAX_COLLECTION_PAGE {
        let h = f
            .client
            .open(CollectionQuery::all(f.scope.clone()))
            .unwrap()
            .handle;
        search.add_collection(&f.client, &h, 0).unwrap();
    }
    assert_eq!(
        search.add_collection(&f.client, &handle, 0),
        Err(Error::TooLarge)
    );
}

#[test]
fn stale_snapshot_replacement_failed_refresh_and_regrant_are_fail_closed() {
    let rt = runtime();
    let f = Folder::new(Rows::new("a", 1));
    let (grant, handle) = f.open(true);
    let mut search = DesktopSearch::new(&rt);
    search.add_collection(&f.client, &handle, 0).unwrap();
    let original = search.query(&rt, "", 1).unwrap().remove(0);
    let view = f.client.latest(&handle).unwrap();
    f.update(Ok(Rows::new("b", 1)));
    assert_eq!(view.page(0, 1).unwrap().items[0].id.as_str(), "a0");
    assert!(search.recheck(&rt, &original).is_err());
    let replacement = search.query(&rt, "", 1).unwrap().remove(0);
    assert_eq!(original.label, replacement.label);
    assert_ne!(original.id, replacement.id);
    search.recheck(&rt, &replacement).unwrap();
    f.update(Ok(Rows::new("a", 1)));
    assert_ne!(original.id, search.query(&rt, "", 1).unwrap()[0].id);
    assert!(search.recheck(&rt, &original).is_err());
    f.update(Err(Error::Unavailable));
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
    f.update(Ok(Rows::new("a", 1)));
    let recovered = search.query(&rt, "", 1).unwrap().remove(0);
    drop(grant);
    let (_grant, fresh) = f.open(true);
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
    search.add_collection(&f.client, &fresh, 0).unwrap();
    assert!(search.recheck(&rt, &recovered).is_err());
    assert_ne!(recovered.id, search.query(&rt, "", 1).unwrap()[0].id);
    f.lease.withdraw(&f.scope.collection);
    assert!(search.query(&rt, "", 1).unwrap().is_empty());
}

#[test]
fn change_or_revocation_mid_page_discards_every_row() {
    let rt = runtime();
    let rows = Rows::new("old", 3);
    let f = Folder::new(rows.clone());
    let (grant, handle) = f.open(true);
    let mut search = DesktopSearch::new(&rt);
    search.add_collection(&f.client, &handle, 0).unwrap();
    let lease = f.lease.clone();
    let collection = f.scope.collection.clone();
    *rows.hook.lock().unwrap() = Some(Box::new(move || lease.changed(&collection, false)));
    assert!(search.query(&rt, "", 5).unwrap().is_empty());
    let shown = search.query(&rt, "", 1).unwrap().remove(0);
    *rows.hook.lock().unwrap() = Some(Box::new(move || drop(grant)));
    assert!(search.query(&rt, "", 5).unwrap().is_empty());
    assert!(search.recheck(&rt, &shown).is_err());
}

#[test]
fn later_owner_can_invalidate_an_earlier_page_without_hiding_unrelated_hits() {
    let mut rt = runtime();
    let (item, owner) = staged(&mut rt);
    let app = app("studio");
    rt.install(AppIdentity::TrustedChild, app.clone()).unwrap();
    let f = Folder::new(Rows::new("a", 1));
    let (grant, handle) = f.open(true);
    let mut search = DesktopSearch::new(&rt);
    search.add_application(&rt, &app.app).unwrap();
    search.add_collection(&f.client, &handle, 0).unwrap();
    search.add_object(&rt, &item).unwrap();
    let before = search.query(&rt, "pacific", 5).unwrap();
    assert_eq!(before.last().unwrap().kind, SearchKind::Application);
    assert!(before.iter().any(|r| r.kind == SearchKind::Collection));
    *owner.hook.lock().unwrap() = Some(Box::new(move || drop(grant)));
    let after = search.query(&rt, "pacific", 5).unwrap();
    assert_eq!(after.iter().map(|r| r.kind).collect::<Vec<_>>(), [
        SearchKind::Object,
        SearchKind::Application
    ]);
    rt.shelf().revoke(&item.id).unwrap();
    assert_eq!(
        search.query(&rt, "pacific", 1).unwrap()[0].kind,
        SearchKind::Application
    );
}
