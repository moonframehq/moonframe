//! Host-scoped typed shelf storing ordered display references only.
//!
//! No shelf entry stores bytes, filesystem paths or reusable permits. Every
//! transfer or export asks the item's independent owner to validate and open
//! a fresh source via [`Shelf::resolve`], outside the shelf lock. Resolved
//! sources stay bound to the shelf entry and fail closed if the item is
//! revoked, relinked, expired, removed or disconnected.
use {
    crate::{
        BoundedReader, ChangeGuard, ChangeListeners, DescribePermit, Description, Error, HostId,
        ObjectRef, ObjectSource, ProviderId, ReadOnce, identifiers, lock, valid_label,
        valid_media_type,
    },
    serde::{Deserialize, Serialize},
    std::{
        collections::BTreeMap,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    },
};

identifiers!(ShelfItemId);

pub const MAX_SHELF_ITEMS: usize = 256;
pub const MAX_PAGE_SIZE: usize = 256;
const MAX_REPRESENTATIONS: usize = 16;

type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;
type OwnerKey = (HostId, ProviderId);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShelfState {
    Active,
    Offline,
    Expired,
    Revoked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShelfCursor {
    #[serde(with = "crate::decimal")]
    pub after: u64,
}

/// Ordered display reference kept on the host shelf. Carries no read grant or path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShelfItem {
    pub id: ShelfItemId,
    pub object: ObjectRef,
    pub label: String,
    pub representations: Vec<String>,
    pub state: ShelfState,
    #[serde(with = "crate::decimal")]
    pub order: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShelfPage {
    pub items: Vec<ShelfItem>,
    pub next: Option<ShelfCursor>,
    pub total: usize,
}

/// Freshly validated object returned by an owner during [`Shelf::resolve`].
pub struct ResolvedObject {
    pub object: ObjectRef,
    pub description: Description,
    pub source: Arc<dyn ObjectSource>,
}

/// Outcome returned by a [`ShelfOwner`] when re-validating a staged reference.
pub enum Resolution {
    Ready(ResolvedObject),
    Expired,
    Revoked,
}

/// Independent source owner registered on a host shelf.
///
/// Methods are always invoked after releasing the shelf lock.
pub trait ShelfOwner: Send + Sync {
    /// Re-validate a staged reference before any transfer or foreign export.
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error>;

    /// Optionally rebind an expired or stale reference to a fresh object
    /// owned by this same `(origin, provider)` and `kind`.
    fn relink(
        &self,
        staged: &ObjectRef,
        hint: Option<&ObjectRef>,
    ) -> Result<ResolvedObject, Error> {
        let _ = (staged, hint);
        Err(Error::Unsupported)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ResolveToken {
    id: ShelfItemId,
    object: ObjectRef,
    pub(crate) version: u64,
    owner_key: OwnerKey,
    pub(crate) owner_generation: u64,
}

/// Binds a resolved [`ObjectSource`] to its shelf entry so revoking, relinking,
/// removing, expiring or disconnecting the item immediately blocks `describe`,
/// `open` and subsequent `BoundedReader::read` calls.
struct ShelfScopedSource {
    shelf: Shelf,
    token: ResolveToken,
    revoked_flag: Arc<AtomicBool>,
    inner: Arc<dyn ObjectSource>,
}

impl ObjectSource for ShelfScopedSource {
    fn describe(&self, permit: &DescribePermit) -> Result<Description, Error> {
        self.shelf.verify_unchanged(&self.token)?;
        self.inner.describe(permit)
    }

    fn open(&self, permit: ReadOnce) -> Result<BoundedReader, Error> {
        self.shelf.verify_unchanged(&self.token)?;
        let mut reader = self.inner.open(permit)?;
        self.shelf.verify_unchanged(&self.token)?;
        let shelf = self.shelf.clone();
        let token = self.token.clone();
        let revoked = self.revoked_flag.clone();
        reader.bind_check(move || {
            if revoked.load(Ordering::Acquire) {
                return Err(Error::Denied);
            }
            shelf.verify_unchanged(&token)
        });
        Ok(reader)
    }
}

struct OwnerEntry {
    generation: u64,
    owner: Arc<dyn ShelfOwner>,
}

struct StoredItem {
    id: ShelfItemId,
    object: ObjectRef,
    label: String,
    representations: Vec<String>,
    order: u64,
    version: u64,
    expires_at: Option<Instant>,
    expired: bool,
    revoked: bool,
    revoked_flag: Arc<AtomicBool>,
}

impl StoredItem {
    fn is_expired(&self, now: Instant) -> bool {
        self.expired || self.expires_at.is_some_and(|deadline| now >= deadline)
    }

    fn effective_state(&self, now: Instant, owners: &BTreeMap<OwnerKey, OwnerEntry>) -> ShelfState {
        if self.revoked {
            return ShelfState::Revoked;
        }
        if self.is_expired(now) {
            return ShelfState::Expired;
        }
        if !owners.contains_key(&(self.object.origin.clone(), self.object.provider.clone())) {
            return ShelfState::Offline;
        }
        ShelfState::Active
    }

    fn snapshot(&self, now: Instant, owners: &BTreeMap<OwnerKey, OwnerEntry>) -> ShelfItem {
        ShelfItem {
            id: self.id.clone(),
            object: self.object.clone(),
            label: self.label.clone(),
            representations: self.representations.clone(),
            state: self.effective_state(now, owners),
            order: self.order,
        }
    }

    fn mark_revoked(&mut self) {
        self.revoked = true;
        self.revoked_flag.store(true, Ordering::Release);
        self.version += 1;
    }
}

struct ShelfStore {
    owners: BTreeMap<OwnerKey, OwnerEntry>,
    items: BTreeMap<ShelfItemId, StoredItem>,
    next_order: u64,
    next_generation: u64,
}

impl ShelfStore {
    fn check_owner_generation(&self, key: &OwnerKey, expected: u64) -> Result<(), Error> {
        match self.owners.get(key) {
            Some(entry) if entry.generation == expected => Ok(()),
            Some(_) => Err(Error::Stale),
            None => Err(Error::Unavailable),
        }
    }
}

struct ShelfShared {
    store: Mutex<ShelfStore>,
    now: Clock,
    listeners: Arc<Mutex<ChangeListeners>>,
}

/// Host-scoped typed shelf. Construct one per host session; never share globally.
#[derive(Clone)]
pub struct Shelf(Arc<ShelfShared>);

impl Default for Shelf {
    fn default() -> Self {
        Self::new()
    }
}

impl Shelf {
    pub fn new() -> Self {
        Self::with_clock(Arc::new(Instant::now))
    }

    /// Construct a shelf with a custom monotonic clock (e.g. for deterministic expiry tests).
    pub fn with_clock(now: Clock) -> Self {
        Self(Arc::new(ShelfShared {
            store: Mutex::new(ShelfStore {
                owners: BTreeMap::new(),
                items: BTreeMap::new(),
                next_order: 0,
                next_generation: 0,
            }),
            now,
            listeners: Arc::default(),
        }))
    }

    /// Current monotonic instant according to this shelf's clock.
    pub fn now(&self) -> Instant {
        (self.0.now)()
    }

    /// Subscribe to shelf state changes (stage, remove, revoke, relink, owner
    /// connect/disconnect, expiry transitions). Callbacks run outside locks.
    pub fn on_change(&self, notify: Arc<dyn Fn() + Send + Sync>) -> ChangeGuard {
        ChangeListeners::subscribe(&self.0.listeners, notify)
    }

    /// Earliest upcoming TTL deadline strictly after `now`, across active or
    /// offline items. Enables exact-deadline wakeup without periodic polling.
    pub fn next_expiry(&self) -> Option<Instant> {
        let now = (self.0.now)();
        let store = lock(&self.0.store);
        store
            .items
            .values()
            .filter(|item| !item.revoked && !item.expired)
            .filter_map(|item| item.expires_at.filter(|&deadline| deadline > now))
            .min()
    }

    /// Register an independent owner for `(origin, provider)`.
    /// Dropping the returned [`OwnerLease`] marks its staged items [`ShelfState::Offline`].
    pub fn register_owner(
        &self,
        origin: HostId,
        provider: ProviderId,
        owner: Arc<dyn ShelfOwner>,
    ) -> Result<OwnerLease, Error> {
        let key = (origin.clone(), provider.clone());
        let generation = {
            let mut store = lock(&self.0.store);
            if store.owners.contains_key(&key) {
                return Err(Error::Conflict);
            }
            store.next_generation = store
                .next_generation
                .checked_add(1)
                .ok_or(Error::Unavailable)?;
            let generation = store.next_generation;
            store.owners.insert(key, OwnerEntry { generation, owner });
            generation
        };
        ChangeListeners::notify(&self.0.listeners);
        Ok(OwnerLease {
            shared: self.0.clone(),
            origin,
            provider,
            generation,
        })
    }

    /// Stage an ordered display reference for an online owner.
    pub fn stage(
        &self,
        object: ObjectRef,
        description: Description,
        ttl: Option<Duration>,
    ) -> Result<ShelfItem, Error> {
        let (label, representations) = validate_description(description)?;
        let now = (self.0.now)();
        let expires_at = compute_deadline(now, ttl)?;
        let item = {
            let mut store = lock(&self.0.store);
            let owner_key = (object.origin.clone(), object.provider.clone());
            if !store.owners.contains_key(&owner_key) {
                return Err(Error::Unavailable);
            }
            if store.items.len() >= MAX_SHELF_ITEMS {
                return Err(Error::Busy);
            }
            store.next_order = store.next_order.checked_add(1).ok_or(Error::Unavailable)?;
            let id = ShelfItemId::random();
            let entry = StoredItem {
                id: id.clone(),
                object,
                label,
                representations,
                order: store.next_order,
                version: 1,
                expires_at,
                expired: false,
                revoked: false,
                revoked_flag: Arc::new(AtomicBool::new(false)),
            };
            let item = entry.snapshot(now, &store.owners);
            store.items.insert(id, entry);
            item
        };
        ChangeListeners::notify(&self.0.listeners);
        Ok(item)
    }

    /// List staged references in insertion order without calling into owners or IO.
    pub fn list(&self, cursor: Option<ShelfCursor>, limit: usize) -> Result<ShelfPage, Error> {
        if limit == 0 || limit > MAX_PAGE_SIZE {
            return Err(Error::Invalid);
        }
        let now = (self.0.now)();
        let store = lock(&self.0.store);
        let mut ordered: Vec<&StoredItem> = store.items.values().collect();
        ordered.sort_by_key(|item| item.order);
        let total = ordered.len();
        let after = cursor.map_or(0, |c| c.after);
        let mut items = Vec::new();
        let mut has_more = false;
        for entry in ordered.into_iter().filter(|entry| entry.order > after) {
            if items.len() == limit {
                has_more = true;
                break;
            }
            items.push(entry.snapshot(now, &store.owners));
        }
        let next = if has_more {
            items.last().map(|last| ShelfCursor { after: last.order })
        } else {
            None
        };
        Ok(ShelfPage { items, next, total })
    }

    /// Inspect one staged item's current display metadata and state.
    pub fn get(&self, id: &ShelfItemId) -> Result<ShelfItem, Error> {
        let now = (self.0.now)();
        let store = lock(&self.0.store);
        let entry = store.items.get(id).ok_or(Error::Stale)?;
        Ok(entry.snapshot(now, &store.owners))
    }

    // Capture the same lifetime as resolve_checked without calling an owner.
    pub(crate) fn search_token(&self, shown: &ShelfItem) -> Result<ResolveToken, Error> {
        let now = (self.0.now)();
        let store = lock(&self.0.store);
        let entry = store.items.get(&shown.id).ok_or(Error::Stale)?;
        if shown.state != ShelfState::Active || entry.snapshot(now, &store.owners) != *shown {
            return Err(Error::Stale);
        }
        let owner_key = (entry.object.origin.clone(), entry.object.provider.clone());
        let owner = store.owners.get(&owner_key).ok_or(Error::Unavailable)?;
        Ok(ResolveToken {
            id: shown.id.clone(),
            object: entry.object.clone(),
            version: entry.version,
            owner_key,
            owner_generation: owner.generation,
        })
    }

    /// Remove any staged item, including offline, expired or revoked entries.
    pub fn remove(&self, id: &ShelfItemId) -> Result<ShelfItem, Error> {
        let now = (self.0.now)();
        let item = {
            let mut store = lock(&self.0.store);
            let ShelfStore { items, owners, .. } = &mut *store;
            let entry = items.remove(id).ok_or(Error::Stale)?;
            entry.revoked_flag.store(true, Ordering::Release);
            entry.snapshot(now, owners)
        };
        ChangeListeners::notify(&self.0.listeners);
        Ok(item)
    }

    /// Explicitly revoke a staged item so it can no longer be resolved, opened,
    /// read or exported.
    pub fn revoke(&self, id: &ShelfItemId) -> Result<ShelfItem, Error> {
        let now = (self.0.now)();
        let item = {
            let mut store = lock(&self.0.store);
            let ShelfStore { items, owners, .. } = &mut *store;
            let entry = items.get_mut(id).ok_or(Error::Stale)?;
            entry.mark_revoked();
            entry.snapshot(now, owners)
        };
        ChangeListeners::notify(&self.0.listeners);
        Ok(item)
    }

    /// Ask the item's owner to re-validate it afresh before transfer or export.
    /// The returned `source` stays bound to the shelf entry and fails closed if
    /// the entry is subsequently revoked, relinked, expired, removed or offline.
    pub fn resolve(&self, id: &ShelfItemId) -> Result<ResolvedObject, Error> {
        self.resolve_checked(id).map(|(resolved, _)| resolved)
    }

    pub(crate) fn resolve_checked(
        &self,
        id: &ShelfItemId,
    ) -> Result<(ResolvedObject, ResolveToken), Error> {
        let now = (self.0.now)();
        let pre = {
            let mut store = lock(&self.0.store);
            let ShelfStore { items, owners, .. } = &mut *store;
            let entry = items.get_mut(id).ok_or(Error::Stale)?;
            if entry.revoked {
                return Err(Error::Denied);
            }
            if entry.is_expired(now) {
                let changed = !entry.expired;
                entry.expired = true;
                drop(store);
                if changed {
                    ChangeListeners::notify(&self.0.listeners);
                }
                return Err(Error::Stale);
            }
            let key = (entry.object.origin.clone(), entry.object.provider.clone());
            let owner_entry = owners.get(&key).ok_or(Error::Unavailable)?;
            (
                entry.object.clone(),
                entry.version,
                key,
                owner_entry.generation,
                owner_entry.owner.clone(),
            )
        };
        let (staged, version, owner_key, owner_generation, owner) = pre;

        // Never hold the shelf lock while entering owner code.
        let outcome = owner.resolve(&staged);
        let after = (self.0.now)();
        let mut notify = false;
        let result = {
            let mut store = lock(&self.0.store);

            // Guard every return from owner callbacks against owner offline /
            // re-registration, concurrent relink/version changes, revoke and TTL expiry.
            store.check_owner_generation(&owner_key, owner_generation)?;
            let entry = store.items.get_mut(id).ok_or(Error::Stale)?;
            if entry.revoked {
                return Err(Error::Denied);
            }
            if entry.version != version {
                return Err(Error::Stale);
            }
            if entry.is_expired(after) {
                notify = !entry.expired;
                entry.expired = true;
                Err(Error::Stale)
            } else {
                match outcome {
                    Ok(Resolution::Ready(mut resolved)) => {
                        // Apart from explicit relink, resolve must return the exact staged identity.
                        if resolved.object.origin != staged.origin
                            || resolved.object.provider != staged.provider
                            || resolved.object.kind != staged.kind
                            || resolved.object.id != staged.id
                        {
                            Err(Error::Denied)
                        } else if resolved.object.revision != staged.revision {
                            notify = !entry.expired;
                            entry.expired = true;
                            Err(Error::Stale)
                        } else {
                            let _ = validate_description(resolved.description.clone())?;
                            let token = ResolveToken {
                                id: id.clone(),
                                object: staged,
                                version,
                                owner_key,
                                owner_generation,
                            };
                            let scoped = ShelfScopedSource {
                                shelf: self.clone(),
                                token: token.clone(),
                                revoked_flag: entry.revoked_flag.clone(),
                                inner: resolved.source,
                            };
                            resolved.source = Arc::new(scoped);
                            Ok((resolved, token))
                        }
                    },
                    Ok(Resolution::Expired) => {
                        notify = !entry.expired;
                        entry.expired = true;
                        Err(Error::Stale)
                    },
                    Ok(Resolution::Revoked) => {
                        entry.mark_revoked();
                        notify = true;
                        Err(Error::Denied)
                    },
                    Err(err) => {
                        match err {
                            Error::Stale => {
                                notify = !entry.expired;
                                entry.expired = true;
                            },
                            Error::Denied => {
                                entry.mark_revoked();
                                notify = true;
                            },
                            _ => {},
                        }
                        Err(err)
                    },
                }
            }
        };
        if notify {
            ChangeListeners::notify(&self.0.listeners);
        }
        result
    }

    /// Re-check that a previously resolved item has not been revoked, expired,
    /// relinked, removed or disconnected since [`Self::resolve_checked`].
    pub(crate) fn verify_unchanged(&self, token: &ResolveToken) -> Result<(), Error> {
        let now = (self.0.now)();
        let mut notify = false;
        let result = {
            let mut store = lock(&self.0.store);
            store.check_owner_generation(&token.owner_key, token.owner_generation)?;
            let entry = store.items.get_mut(&token.id).ok_or(Error::Stale)?;
            if entry.revoked {
                Err(Error::Denied)
            } else if entry.version != token.version || entry.object != token.object {
                Err(Error::Stale)
            } else if entry.is_expired(now) {
                notify = !entry.expired;
                entry.expired = true;
                Err(Error::Stale)
            } else {
                Ok(())
            }
        };
        if notify {
            ChangeListeners::notify(&self.0.listeners);
        }
        result
    }

    /// Ask the item's owner to relink an expired or moved entry, preserving its
    /// [`ShelfItemId`] and shelf order while refreshing its display reference and TTL.
    pub fn relink(
        &self,
        id: &ShelfItemId,
        hint: Option<ObjectRef>,
        ttl: Option<Duration>,
    ) -> Result<ShelfItem, Error> {
        if ttl == Some(Duration::ZERO) {
            return Err(Error::Invalid);
        }
        let (staged, version, owner_key, owner_generation, owner) = {
            let store = lock(&self.0.store);
            let entry = store.items.get(id).ok_or(Error::Stale)?;
            if entry.revoked {
                return Err(Error::Denied);
            }
            if let Some(ref replacement) = hint
                && (replacement.origin != entry.object.origin
                    || replacement.provider != entry.object.provider
                    || replacement.kind != entry.object.kind)
            {
                return Err(Error::Denied);
            }
            let key = (entry.object.origin.clone(), entry.object.provider.clone());
            let owner_entry = store.owners.get(&key).ok_or(Error::Unavailable)?;
            (
                entry.object.clone(),
                entry.version,
                key,
                owner_entry.generation,
                owner_entry.owner.clone(),
            )
        };

        let resolved = owner.relink(&staged, hint.as_ref())?;
        if resolved.object.origin != staged.origin
            || resolved.object.provider != staged.provider
            || resolved.object.kind != staged.kind
        {
            return Err(Error::Denied);
        }
        let (label, representations) = validate_description(resolved.description)?;
        let now = (self.0.now)();
        let expires_at = compute_deadline(now, ttl)?;

        let item = {
            let mut store = lock(&self.0.store);
            store.check_owner_generation(&owner_key, owner_generation)?;
            let ShelfStore { items, owners, .. } = &mut *store;
            let entry = items.get_mut(id).ok_or(Error::Stale)?;
            if entry.revoked {
                return Err(Error::Denied);
            }
            if entry.version != version {
                return Err(Error::Stale);
            }
            entry.revoked_flag.store(true, Ordering::Release);
            entry.revoked_flag = Arc::new(AtomicBool::new(false));
            entry.object = resolved.object;
            entry.label = label;
            entry.representations = representations;
            entry.expired = false;
            entry.expires_at = expires_at;
            entry.version += 1;
            entry.snapshot(now, owners)
        };
        ChangeListeners::notify(&self.0.listeners);
        Ok(item)
    }
}

/// Active lease binding one independent owner to a host shelf.
///
/// Operations on the lease are strictly scoped to `(origin, provider)`: one
/// owner can never stage or revoke items on behalf of another owner.
pub struct OwnerLease {
    shared: Arc<ShelfShared>,
    origin: HostId,
    provider: ProviderId,
    generation: u64,
}

impl OwnerLease {
    pub fn origin(&self) -> &HostId {
        &self.origin
    }

    pub fn provider(&self) -> &ProviderId {
        &self.provider
    }

    /// Stage an item owned by this lease's exact `(origin, provider)`.
    pub fn stage(
        &self,
        object: ObjectRef,
        description: Description,
        ttl: Option<Duration>,
    ) -> Result<ShelfItem, Error> {
        if object.origin != self.origin || object.provider != self.provider {
            return Err(Error::Denied);
        }
        Shelf(self.shared.clone()).stage(object, description, ttl)
    }

    /// Revoke one staged item owned by this lease's exact `(origin, provider)`.
    pub fn revoke(&self, id: &ShelfItemId) -> Result<ShelfItem, Error> {
        let now = (self.shared.now)();
        let item = {
            let mut store = lock(&self.shared.store);
            let ShelfStore { items, owners, .. } = &mut *store;
            let entry = items.get_mut(id).ok_or(Error::Stale)?;
            if entry.object.origin != self.origin || entry.object.provider != self.provider {
                return Err(Error::Denied);
            }
            entry.mark_revoked();
            entry.snapshot(now, owners)
        };
        ChangeListeners::notify(&self.shared.listeners);
        Ok(item)
    }

    /// Revoke every staged item owned by this lease.
    pub fn revoke_all(&self) {
        let mut changed = false;
        {
            let mut store = lock(&self.shared.store);
            for entry in store.items.values_mut() {
                if entry.object.origin == self.origin && entry.object.provider == self.provider {
                    entry.mark_revoked();
                    changed = true;
                }
            }
        }
        if changed {
            ChangeListeners::notify(&self.shared.listeners);
        }
    }
}

impl Drop for OwnerLease {
    fn drop(&mut self) {
        let key = (self.origin.clone(), self.provider.clone());
        let removed = {
            let mut store = lock(&self.shared.store);
            if store
                .owners
                .get(&key)
                .is_some_and(|entry| entry.generation == self.generation)
            {
                store.owners.remove(&key).is_some()
            } else {
                false
            }
        };
        if removed {
            ChangeListeners::notify(&self.shared.listeners);
        }
    }
}

fn compute_deadline(now: Instant, ttl: Option<Duration>) -> Result<Option<Instant>, Error> {
    match ttl {
        None => Ok(None),
        Some(Duration::ZERO) => Err(Error::Invalid),
        Some(duration) => now.checked_add(duration).map(Some).ok_or(Error::Invalid),
    }
}

fn validate_description(description: Description) -> Result<(String, Vec<String>), Error> {
    if !valid_label(&description.label)
        || description.representations.is_empty()
        || description.representations.len() > MAX_REPRESENTATIONS
    {
        return Err(Error::Invalid);
    }
    let mut unique = Vec::with_capacity(description.representations.len());
    for rep in description.representations {
        if !valid_media_type(&rep) {
            return Err(Error::Invalid);
        }
        if !unique.contains(&rep) {
            unique.push(rep);
        }
    }
    Ok((description.label, unique))
}
