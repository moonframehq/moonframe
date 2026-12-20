//! Authorized, revisioned pages over a collection another owner keeps.
//!
//! A trusted host registers a [`CollectionSource`] and grants one scope to one
//! [`CollectionClient`]. The client pages at an exact revision, so a row number
//! can never silently mean another object. Contents that changed make the
//! revision stale. The caller then finds its object again by stable ID.
//!
//! Nothing here polls: a source reports a change, and the projection is
//! refreshed by the worker that next asks for it.

// keep-sorted start
mod handle;
mod types;
mod view;
mod watch;
// keep-sorted end

pub use {
    types::{
        COLLECTION_ANCHOR_VERSION, CollectionAccess, CollectionAnchor, CollectionEvent,
        CollectionHandle, CollectionId, CollectionItem, CollectionPage, CollectionQuery,
        CollectionScope, CollectionSort, CollectionState, ItemId, MAX_COLLECTION_HANDLES,
        MAX_COLLECTION_PAGE, MAX_QUERY_BYTES,
    },
    view::CollectionView,
    watch::{CollectionWatch, CollectionWatchCanceller},
};

use {
    crate::{Error, HostId, ProviderId, lock},
    handle::Open,
    std::{
        collections::BTreeMap,
        sync::{Arc, Mutex, Weak},
    },
};

/// The owner's side. Called on the client's worker, with no registry lock held.
pub trait CollectionSource: Send + Sync {
    /// Start a projection. `access` has already been checked against `query`;
    /// the source still decides which objects the scope covers.
    fn open(
        &self,
        query: &CollectionQuery,
        access: CollectionAccess,
    ) -> Result<Box<dyn CollectionProjection>, Error>;
}

/// One query over a live collection.
pub trait CollectionProjection: Send {
    /// The contents now. Return the same [`Arc`] while nothing changed.
    fn refresh(&mut self) -> Result<Arc<dyn CollectionSnapshot>, Error>;
}

/// Immutable ordered contents. Build items on demand, never eagerly.
pub trait CollectionSnapshot: Send + Sync {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn item(&self, index: usize) -> Option<CollectionItem>;
    /// The row showing exactly this object. `None` if it is gone, replaced or
    /// ambiguous. Never a guess from its old position or its name.
    fn find(&self, id: &ItemId) -> Option<usize>;
}

type SourceKey = (HostId, ProviderId);

struct SourceEntry {
    generation: u64,
    source: Arc<dyn CollectionSource>,
}

struct GrantEntry {
    client: u64,
    scope: CollectionScope,
    access: CollectionAccess,
}

#[derive(Default)]
struct Store {
    next: u64,
    sources: BTreeMap<SourceKey, SourceEntry>,
    grants: BTreeMap<u64, GrantEntry>,
    handles: BTreeMap<CollectionHandle, Arc<Open>>,
}

impl Store {
    fn next(&mut self) -> Result<u64, Error> {
        self.next = self.next.checked_add(1).ok_or(Error::Unavailable)?;
        Ok(self.next)
    }

    /// Remove matching handles. End them after releasing the store lock.
    fn take(&mut self, matches: impl Fn(&Open) -> bool) -> Vec<Arc<Open>> {
        self.handles
            .extract_if(.., |_, open| matches(open))
            .map(|(_, open)| open)
            .collect()
    }
}

fn end(handles: Vec<Arc<Open>>, code: Error) {
    for open in handles {
        open.end(code);
    }
}

/// Construct one per host session. Cloning shares the same registry.
#[derive(Clone, Default)]
pub struct CollectionRegistry(Arc<Mutex<Store>>);

impl CollectionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create one client per authenticated caller. It can open nothing until
    /// the host grants it a scope.
    pub fn client(&self) -> CollectionClient {
        let mut store = lock(&self.0);
        // A wrapped counter could alias a live caller. Saturating cannot: the
        // reserved last ID is never granted anything.
        store.next = store.next.saturating_add(1);
        CollectionClient(Arc::new(Session {
            id: store.next,
            store: self.0.clone(),
        }))
    }

    /// Keep the lease for the owner's lifetime. Dropping it ends every open
    /// handle with [`Error::Unavailable`].
    pub fn register(
        &self,
        origin: HostId,
        provider: ProviderId,
        source: Arc<dyn CollectionSource>,
    ) -> Result<CollectionLease, Error> {
        let key = (origin, provider);
        let mut store = lock(&self.0);
        if store.sources.contains_key(&key) {
            return Err(Error::Conflict);
        }
        let generation = store.next()?;
        store
            .sources
            .insert(key.clone(), SourceEntry { generation, source });
        Ok(CollectionLease {
            store: Arc::downgrade(&self.0),
            key,
            generation,
        })
    }

    /// Authorize one exact scope for one caller, after the host has checked
    /// the person's intent. Dropping the grant ends the handles it opened.
    pub fn grant(
        &self,
        client: &CollectionClient,
        scope: CollectionScope,
        access: CollectionAccess,
    ) -> Result<CollectionGrant, Error> {
        if !Arc::ptr_eq(&self.0, &client.0.store) {
            return Err(Error::Denied);
        }
        let mut store = lock(&self.0);
        if store.next == u64::MAX {
            return Err(Error::Unavailable);
        }
        if store
            .grants
            .values()
            .any(|grant| grant.client == client.0.id && grant.scope == scope)
        {
            return Err(Error::Conflict);
        }
        let id = store.next()?;
        store.grants.insert(id, GrantEntry {
            client: client.0.id,
            scope,
            access,
        });
        Ok(CollectionGrant {
            store: Arc::downgrade(&self.0),
            id,
        })
    }
}

/// Authority for one caller and scope. Never serialize it.
#[must_use = "dropping the grant revokes it"]
pub struct CollectionGrant {
    store: Weak<Mutex<Store>>,
    id: u64,
}

impl Drop for CollectionGrant {
    fn drop(&mut self) {
        let Some(store) = self.store.upgrade() else {
            return;
        };
        let handles = {
            let mut store = lock(&store);
            store.grants.remove(&self.id);
            store.take(|open| open.grant == self.id)
        };
        end(handles, Error::Denied);
    }
}

/// The registered source's way to report changes. Safe on any thread: it only
/// marks handles and wakes their workers.
#[must_use = "dropping the lease disconnects the source"]
pub struct CollectionLease {
    store: Weak<Mutex<Store>>,
    key: SourceKey,
    generation: u64,
}

impl CollectionLease {
    pub fn scope(&self, collection: CollectionId) -> CollectionScope {
        CollectionScope {
            origin: self.key.0.clone(),
            provider: self.key.1.clone(),
            collection,
        }
    }

    /// Report new contents. Set `missed` when the owner lost notifications and
    /// cannot say what happened in between.
    pub fn changed(&self, collection: &CollectionId, missed: bool) {
        let Some(store) = self.store.upgrade() else {
            return;
        };
        let handles: Vec<_> = lock(&store)
            .handles
            .values()
            .filter(|open| self.owns(open, collection))
            .cloned()
            .collect();
        for open in handles {
            open.mark(missed);
        }
    }

    /// Stop serving a collection, for example when its folder is closed.
    pub fn withdraw(&self, collection: &CollectionId) {
        let Some(store) = self.store.upgrade() else {
            return;
        };
        let handles = lock(&store).take(|open| self.owns(open, collection));
        end(handles, Error::Unavailable);
    }

    fn owns(&self, open: &Open, collection: &CollectionId) -> bool {
        open.source == self.generation && open.scope.collection == *collection
    }
}

impl Drop for CollectionLease {
    fn drop(&mut self) {
        let Some(store) = self.store.upgrade() else {
            return;
        };
        let handles = {
            let mut store = lock(&store);
            if store
                .sources
                .get(&self.key)
                .is_some_and(|entry| entry.generation == self.generation)
            {
                store.sources.remove(&self.key);
            }
            store.take(|open| open.source == self.generation)
        };
        end(handles, Error::Unavailable);
    }
}

struct Session {
    id: u64,
    store: Arc<Mutex<Store>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let handles = {
            let mut store = lock(&self.store);
            store.grants.retain(|_, grant| grant.client != self.id);
            store.take(|open| open.client == self.id)
        };
        end(handles, Error::Unavailable);
    }
}

/// One caller's bound connection. A handle that is closed, revoked or lost its
/// owner is [`Error::Stale`]: open again, which says why if it cannot. A watch
/// already waiting gets the reason itself. Every method may compute a projection, so
/// call them on a worker. Clones share grants and handles.
#[derive(Clone)]
pub struct CollectionClient(Arc<Session>);

pub(crate) struct SearchCollection(Weak<Session>);

impl SearchCollection {
    pub(crate) fn client(&self) -> Result<CollectionClient, Error> {
        self.0.upgrade().map(CollectionClient).ok_or(Error::Stale)
    }

    pub(crate) fn matches(&self, client: &CollectionClient) -> bool {
        self.0.ptr_eq(&Arc::downgrade(&client.0))
    }
}

impl CollectionClient {
    pub(crate) fn search_scope(
        &self,
        handle: &CollectionHandle,
    ) -> Result<(SearchCollection, CollectionScope), Error> {
        let open = self.opened(handle)?;
        let store = lock(&self.0.store);
        if !store
            .grants
            .get(&open.grant)
            .is_some_and(|grant| grant.access.search)
        {
            return Err(Error::Denied);
        }
        Ok((
            SearchCollection(Arc::downgrade(&self.0)),
            open.scope.clone(),
        ))
    }

    pub(crate) fn check_revision(
        &self,
        handle: &CollectionHandle,
        revision: u64,
    ) -> Result<(), Error> {
        self.opened(handle)?.at(revision).map(drop)
    }

    pub fn open(&self, query: CollectionQuery) -> Result<CollectionState, Error> {
        query.validate()?;
        let handle = CollectionHandle::random();
        let (open, source, access) = {
            let mut store = lock(&self.0.store);
            let (&grant, entry) = store
                .grants
                .iter()
                .find(|(_, grant)| grant.client == self.0.id && grant.scope == query.scope)
                .ok_or(Error::Denied)?;
            let access = entry.access;
            if (query.hidden && !access.hidden) || (!query.text.is_empty() && !access.search) {
                return Err(Error::Denied);
            }
            if store
                .handles
                .values()
                .filter(|open| open.client == self.0.id)
                .count()
                >= MAX_COLLECTION_HANDLES
            {
                return Err(Error::Busy);
            }
            let key = (query.scope.origin.clone(), query.scope.provider.clone());
            let entry = store.sources.get(&key).ok_or(Error::Unavailable)?;
            let source = entry.source.clone();
            let open = Arc::new(Open::new(
                self.0.id,
                grant,
                entry.generation,
                query.scope.clone(),
            ));
            // Registered before the source reads anything, so a change or a
            // revocation during the read still reaches this handle.
            store.handles.insert(handle.clone(), open.clone());
            (open, source, access)
        };
        let started = source
            .open(&query, access)
            .and_then(|projection| open.start(projection));
        match started {
            Ok((revision, total)) => Ok(CollectionState {
                handle,
                revision,
                total,
            }),
            Err(error) => {
                lock(&self.0.store).handles.remove(&handle);
                open.end(error);
                Err(error)
            },
        }
    }

    fn opened(&self, handle: &CollectionHandle) -> Result<Arc<Open>, Error> {
        lock(&self.0.store)
            .handles
            .get(handle)
            .filter(|open| open.client == self.0.id)
            .cloned()
            .ok_or(Error::Stale)
    }

    /// The latest revision and length, refreshing the projection if needed.
    pub fn current(&self, handle: &CollectionHandle) -> Result<CollectionState, Error> {
        Ok(self.latest(handle)?.state().clone())
    }

    /// The newest contents, for reading several parts that must agree.
    pub fn latest(&self, handle: &CollectionHandle) -> Result<CollectionView, Error> {
        let open = self.opened(handle)?;
        let latest = open.refresh()?.latest?;
        let state = CollectionState {
            handle: handle.clone(),
            revision: latest.revision,
            total: latest.snapshot.len() as u64,
        };
        Ok(CollectionView::new(open, state, latest.snapshot))
    }

    /// Exactly `revision`, or [`Error::Stale`].
    fn at(&self, handle: &CollectionHandle, revision: u64) -> Result<CollectionView, Error> {
        let open = self.opened(handle)?;
        let snapshot = open.at(revision)?;
        let state = CollectionState {
            handle: handle.clone(),
            revision,
            total: snapshot.len() as u64,
        };
        Ok(CollectionView::new(open, state, snapshot))
    }

    /// [`CollectionView::page`] at exactly this revision.
    pub fn page(
        &self,
        handle: &CollectionHandle,
        revision: u64,
        start: u64,
        count: usize,
    ) -> Result<CollectionPage, Error> {
        if count == 0 || count > MAX_COLLECTION_PAGE {
            return Err(Error::Invalid);
        }
        self.at(handle, revision)?.page(start, count)
    }

    /// [`CollectionView::seek`] at exactly this revision.
    pub fn seek(
        &self,
        handle: &CollectionHandle,
        revision: u64,
        anchor: &CollectionAnchor,
    ) -> Result<Option<u64>, Error> {
        anchor.validate()?;
        if self.opened(handle)?.scope != anchor.scope {
            return Err(Error::Invalid);
        }
        self.at(handle, revision)?.seek(anchor)
    }

    /// Wait for revisions newer than `after` on a worker.
    pub fn watch(&self, handle: &CollectionHandle, after: u64) -> Result<CollectionWatch, Error> {
        CollectionWatch::new(self.opened(handle)?, after)
    }

    pub fn close(&self, handle: &CollectionHandle) -> Result<(), Error> {
        self.opened(handle)?;
        let open = lock(&self.0.store).handles.remove(handle);
        open.ok_or(Error::Stale)?.end(Error::Stale);
        Ok(())
    }
}
