//! Host-owned, bounded search. Run on a worker. No ambient enumeration,
//! invocation, transfer, persisted index or implicit grant.
mod projection;

pub use projection::{
    MAX_SEARCH_ENTRIES, MAX_SEARCH_RESULTS, SearchEntry, SearchKind, search_projection,
};
use {
    crate::{
        AppId, Client, CollectionAnchor, CollectionClient, CollectionHandle, CollectionScope,
        CommandRef, DesktopRuntime, Error, ItemId, MAX_COLLECTION_PAGE, ObjectRef, ShelfItem,
        ShelfItemId, collection::SearchCollection, registry::SearchOffer, shelf::ResolveToken,
        valid_label,
    },
    projection::Query,
    std::collections::{BTreeMap, BTreeSet},
    uuid::Uuid,
};

/// An exact, session-local identity. Never fall back to a label or row index.
/// For collections the item ID is stable across moves, but a new revision
/// requires a fresh result even if the owner reused the same ID.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SearchId {
    Application {
        session: Uuid,
        app: AppId,
    },
    Collection {
        scope: CollectionScope,
        handle: CollectionHandle,
        item: ItemId,
        revision: u64,
    },
    Command {
        target: CommandRef,
        selection: Option<ShelfItemId>,
        grant: Uuid,
    },
    Object {
        item: ShelfItemId,
        object: ObjectRef,
        version: u64,
        owner_generation: u64,
    },
}

type Row = SearchEntry<SearchId>;

struct Binding {
    row: Row,
    token: Option<ResolveToken>,
    offer: Option<SearchOffer>,
}

impl Binding {
    // Cheap checks are repeated after all callbacks. A later provider may
    // have revoked an earlier result while building the same response.
    fn check(&self, runtime: &DesktopRuntime) -> Result<(), Error> {
        if let Some(token) = &self.token {
            runtime.shelf().verify_unchanged(token)?;
        }
        if let SearchId::Command { target, .. } = &self.row.id {
            self.offer.as_ref().ok_or(Error::Denied)?.check(target)?;
        }
        Ok(())
    }

    fn refresh(&self, runtime: &DesktopRuntime) -> Result<(), Error> {
        self.check(runtime)?;
        match &self.row.id {
            SearchId::Application { app, .. } => {
                runtime.search_title(app)?;
            },
            SearchId::Object { item, .. }
            | SearchId::Command {
                selection: Some(item),
                ..
            } => {
                let (_, token) = runtime.shelf().resolve_checked(item)?;
                if Some(&token) != self.token.as_ref() {
                    return Err(Error::Stale);
                }
            },
            _ => {},
        }
        Ok(())
    }
}

struct Window {
    scope: CollectionScope,
    start: u64,
}

impl Window {
    fn rows(
        &self,
        client: &CollectionClient,
        handle: &CollectionHandle,
    ) -> Result<Vec<Row>, Error> {
        let state = client.current(handle)?;
        let page = client.page(handle, state.revision, self.start, MAX_COLLECTION_PAGE)?;
        let mut seen = BTreeSet::new();
        let mut rows = Vec::with_capacity(page.items.len());
        for item in page.items {
            if !seen.insert(item.id.clone()) {
                return Err(Error::Conflict);
            }
            if valid_label(&item.label) {
                rows.push(SearchEntry {
                    id: SearchId::Collection {
                        scope: self.scope.clone(),
                        handle: handle.clone(),
                        item: item.id,
                        revision: state.revision,
                    },
                    label: item.label,
                    source: self.scope.collection.to_string(),
                    kind: SearchKind::Collection,
                });
            }
        }
        client.check_revision(handle, state.revision)?;
        Ok(rows)
    }

    fn recheck(&self, client: &CollectionClient, shown: &Row) -> Result<(), Error> {
        let SearchId::Collection {
            scope,
            handle,
            item,
            revision,
        } = &shown.id
        else {
            return Err(Error::Invalid);
        };
        if scope != &self.scope
            || shown.kind != SearchKind::Collection
            || shown.source != scope.collection.as_str()
        {
            return Err(Error::Stale);
        }
        // seek at the original revision, never in a retained CollectionView.
        let anchor = CollectionAnchor::new(scope.clone(), item.clone(), self.start);
        let index = client
            .seek(handle, *revision, &anchor)?
            .ok_or(Error::Stale)?;
        if index < self.start || index - self.start >= MAX_COLLECTION_PAGE as u64 {
            return Err(Error::Stale);
        }
        let page = client.page(handle, *revision, index, 1)?;
        let current = page.items.first().ok_or(Error::Stale)?;
        if &current.id != item || current.label != shown.label || !valid_label(&current.label) {
            return Err(Error::Stale);
        }
        client.check_revision(handle, *revision)
    }
}

/// Explicit allowlist for one trusted audience. Drop and rebuild when the
/// audience or policy changes. Weak bindings do not prolong either client.
pub struct DesktopSearch {
    session: Uuid,
    recipient: Option<Uuid>,
    bindings: BTreeMap<SearchId, Binding>,
    collections: Option<SearchCollection>,
    windows: BTreeMap<CollectionHandle, Window>,
}

impl DesktopSearch {
    pub fn new(runtime: &DesktopRuntime) -> Self {
        Self {
            session: runtime.search_session(),
            recipient: None,
            bindings: BTreeMap::new(),
            collections: None,
            windows: BTreeMap::new(),
        }
    }

    fn check_runtime(&self, runtime: &DesktopRuntime) -> Result<(), Error> {
        if self.session != runtime.search_session() {
            return Err(Error::Denied);
        }
        runtime.active()
    }

    fn reserve(&self, count: usize) -> Result<(), Error> {
        if self.bindings.len() + MAX_COLLECTION_PAGE * self.windows.len() + count
            > MAX_SEARCH_ENTRIES
        {
            return Err(Error::TooLarge);
        }
        Ok(())
    }

    fn insert(
        &mut self,
        row: Row,
        token: Option<ResolveToken>,
        offer: Option<SearchOffer>,
    ) -> Result<(), Error> {
        self.reserve(1)?;
        if self.bindings.contains_key(&row.id) {
            return Err(Error::Conflict);
        }
        self.bindings
            .insert(row.id.clone(), Binding { row, token, offer });
        Ok(())
    }

    /// Include this admitted installation, even if currently stopped.
    pub fn add_application(&mut self, runtime: &DesktopRuntime, app: &AppId) -> Result<(), Error> {
        self.check_runtime(runtime)?;
        self.reserve(1)?;
        let row = SearchEntry {
            id: SearchId::Application {
                session: self.session,
                app: app.clone(),
            },
            label: runtime.search_title(app)?.to_owned(),
            source: app.to_string(),
            kind: SearchKind::Application,
        };
        self.insert(row, None, None)
    }

    /// Pin one staged row. Owner resolution happens on matching queries and recheck.
    pub fn add_object(&mut self, runtime: &DesktopRuntime, item: &ShelfItem) -> Result<(), Error> {
        self.check_runtime(runtime)?;
        let token = runtime.shelf().search_token(item)?;
        let row = SearchEntry {
            id: SearchId::Object {
                item: item.id.clone(),
                object: item.object.clone(),
                version: token.version,
                owner_generation: token.owner_generation,
            },
            label: item.label.clone(),
            source: item.object.provider.to_string(),
            kind: SearchKind::Object,
        };
        self.insert(row, Some(token), None)
    }

    /// Include one enabled, unused grant. Object commands require the exact
    /// shelf selection approved through [DesktopRuntime::offer] or
    /// [DesktopRuntime::offer_checked].
    pub fn add_command(
        &mut self,
        runtime: &DesktopRuntime,
        client: &Client,
        target: &CommandRef,
        selection: Option<&ShelfItem>,
    ) -> Result<(), Error> {
        self.check_runtime(runtime)?;
        if !runtime.registry().owns(client) {
            return Err(Error::Denied);
        }
        let token = selection
            .map(|item| runtime.shelf().search_token(item))
            .transpose()?;
        let (recipient, grant, label, offer) =
            client.search_offer(target, selection.map(|item| &item.object), token.as_ref())?;
        if self.recipient.is_some_and(|bound| bound != recipient) {
            return Err(Error::Denied);
        }
        offer.check(target)?;
        let row = SearchEntry {
            id: SearchId::Command {
                target: target.clone(),
                selection: selection.map(|item| item.id.clone()),
                grant,
            },
            label,
            source: target.instance.to_string(),
            kind: SearchKind::Command,
        };
        self.insert(row, token, Some(offer))?;
        self.recipient = Some(recipient);
        Ok(())
    }

    /// Search a single bounded window of an existing projection. To search
    /// beyond this window, open a text-filtered query at the provider.
    pub fn add_collection(
        &mut self,
        client: &CollectionClient,
        handle: &CollectionHandle,
        start: u64,
    ) -> Result<(), Error> {
        self.reserve(MAX_COLLECTION_PAGE)?;
        if self
            .collections
            .as_ref()
            .is_some_and(|bound| !bound.matches(client))
        {
            return Err(Error::Denied);
        }
        if self.windows.contains_key(handle) {
            return Err(Error::Conflict);
        }
        let (bound, scope) = client.search_scope(handle)?;
        self.collections = Some(bound);
        self.windows.insert(handle.clone(), Window { scope, start });
        Ok(())
    }

    fn client(&self) -> Result<CollectionClient, Error> {
        self.collections.as_ref().ok_or(Error::Denied)?.client()
    }

    /// Fail closed per source. Stale rows and unavailable owners are omitted.
    pub fn query(
        &self,
        runtime: &DesktopRuntime,
        text: &str,
        limit: usize,
    ) -> Result<Vec<Row>, Error> {
        self.check_runtime(runtime)?;
        let query = Query::new(text, limit)?;
        let mut pages = Vec::new();
        if let Ok(client) = self.client() {
            for (handle, window) in &self.windows {
                if let Ok(rows) = window.rows(&client, handle) {
                    pages.extend(rows);
                }
            }
        }
        let mut candidates = Vec::new();
        let mut ranked = Vec::new();
        for row in self.bindings.values().map(|b| &b.row).chain(&pages) {
            if let Some(score) = query.score(row) {
                ranked.push((score, candidates.len()));
                candidates.push(row);
            }
        }
        // Resolve in rank order, skipping dead candidates until the page fills.
        ranked.sort_unstable();
        let mut results = Vec::with_capacity(limit);
        for (_, index) in ranked {
            let row = candidates[index];
            if let Some(binding) = self.bindings.get(&row.id)
                && binding.refresh(runtime).is_err()
            {
                continue;
            }
            results.push(row.clone());
            if results.len() == limit {
                break;
            }
        }
        results.retain(|row| match &row.id {
            SearchId::Collection {
                handle, revision, ..
            } => self
                .client()
                .and_then(|client| client.check_revision(handle, *revision))
                .is_ok(),
            id => self
                .bindings
                .get(id)
                .is_some_and(|binding| binding.check(runtime).is_ok()),
        });
        Ok(results)
    }

    /// Revalidate one exact displayed result before use. This neither issues a
    /// grant nor replaces the checked operation at the actual point of use.
    pub fn recheck(&self, runtime: &DesktopRuntime, shown: &Row) -> Result<(), Error> {
        self.check_runtime(runtime)?;
        if let SearchId::Collection { handle, .. } = &shown.id {
            return self
                .windows
                .get(handle)
                .ok_or(Error::Stale)?
                .recheck(&self.client()?, shown);
        }
        let binding = self.bindings.get(&shown.id).ok_or(Error::Stale)?;
        if &binding.row != shown {
            return Err(Error::Stale);
        }
        binding.refresh(runtime)?;
        binding.check(runtime)
    }
}
