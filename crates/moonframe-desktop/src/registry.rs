//! A trusted coordinator and per-connection clients. Reserve requests under
//! one lock, then enter provider and receiver code only after releasing it.
use {
    crate::{
        AdmittedInput, BoundedReader, CommandHandler, CommandRef, CommandSpec, DescribePermit,
        DesktopClient, Error, InputSpec, InstanceId, Invocation, ObjectId, ObjectRef, ObjectSource,
        Offer, OperationId, ReadOnce, Reporter, RequestId, Scope, Sequence, Snapshot, Subscription,
        lock,
        operation::{Operation, ReadGuard},
        valid,
    },
    std::{
        collections::BTreeMap,
        sync::{
            Arc, Mutex, Weak,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    },
    uuid::Uuid,
};

const REQUEST_LIMIT: usize = 1024;
const REDEEM_WITHIN: Duration = Duration::from_secs(30);
type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

struct Handler {
    spec: CommandSpec,
    enabled: bool,
    handler: Arc<dyn CommandHandler>,
}

struct Record {
    call: Invocation,
    id: OperationId,
}

#[derive(Default)]
struct Epoch {
    grants: BTreeMap<(CommandRef, Option<ObjectRef>), Weak<Permission>>,
    requests: BTreeMap<RequestId, Record>,
    operations: BTreeMap<OperationId, Arc<Operation>>,
}

impl Epoch {
    fn revoke(&mut self, target: Option<&CommandRef>) {
        self.grants.retain(|(command, _), weak| {
            if target.is_some_and(|t| t != command) {
                return true;
            }
            if let Some(permission) = weak.upgrade() {
                permission.revoked.store(true, Ordering::Release);
            }
            false
        });
    }
}

struct Store {
    handlers: BTreeMap<CommandRef, Handler>,
    generation: u64,
    epochs: BTreeMap<Uuid, Epoch>,
}

struct Shared {
    store: Mutex<Store>,
    now: Clock,
}

/// A host-owned registry. Hand out only the client to a caller.
#[derive(Clone)]
pub struct Registry(Arc<Shared>);

impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}

impl Registry {
    pub fn new() -> Self {
        Self::with_clock(Arc::new(Instant::now))
    }

    pub(crate) fn with_clock(now: Clock) -> Self {
        Self(Arc::new(Shared {
            store: Mutex::new(Store {
                handlers: BTreeMap::new(),
                generation: Uuid::new_v4().as_u64_pair().0,
                epochs: BTreeMap::new(),
            }),
            now,
        }))
    }

    /// A new authenticated session. Clones share its grants and deduplication table.
    pub fn client(&self) -> Client {
        let id = Uuid::new_v4();
        lock(&self.0.store).epochs.insert(id, Epoch::default());
        Client(Arc::new(Session {
            id,
            shared: self.0.clone(),
        }))
    }

    pub fn register(
        &self,
        instance: &str,
        spec: CommandSpec,
        handler: Arc<dyn CommandHandler>,
    ) -> Result<Registration, Error> {
        self.install(instance, None, spec, handler)
    }

    pub fn register_document(
        &self,
        instance: &str,
        document: ObjectId,
        spec: CommandSpec,
        handler: Arc<dyn CommandHandler>,
    ) -> Result<Registration, Error> {
        self.install(instance, Some(document), spec, handler)
    }

    fn install(
        &self,
        instance: &str,
        document: Option<ObjectId>,
        spec: CommandSpec,
        handler: Arc<dyn CommandHandler>,
    ) -> Result<Registration, Error> {
        if (spec.scope == Scope::Document) != document.is_some() || !valid(&spec.title_key) {
            return Err(Error::Invalid);
        }
        if let InputSpec::One {
            kind,
            representation,
        } = &spec.input
            && (kind.as_str() != "audio" || representation != "audio/wav")
        {
            return Err(Error::Unsupported);
        }
        let instance = InstanceId::new(instance)?;
        let mut store = lock(&self.0.store);
        if store.handlers.keys().any(|key| {
            key.instance == instance && key.command == spec.id && key.document == document
        }) {
            return Err(Error::Conflict);
        }
        store.generation = store.generation.checked_add(1).ok_or(Error::Unavailable)?;
        let target = CommandRef {
            generation: store.generation,
            instance,
            document,
            command: spec.id.clone(),
        };
        store.handlers.insert(target.clone(), Handler {
            spec: spec.clone(),
            enabled: true,
            handler,
        });
        Ok(Registration {
            shared: self.0.clone(),
            target,
            spec,
        })
    }

    /// Atomically replace one app instance's registrations under the registry
    /// lock. Safe even if a concurrent `offer_to` still holds an old
    /// `Arc<Registration>` while calling `ObjectSource::describe`.
    pub(crate) fn replace_app(
        &self,
        instance: &InstanceId,
        old_targets: &[CommandRef],
        specs_and_handlers: Vec<(CommandSpec, Arc<dyn CommandHandler>)>,
    ) -> Result<Vec<Registration>, Error> {
        let mut seen = std::collections::BTreeSet::new();
        for (spec, _) in &specs_and_handlers {
            if spec.scope != Scope::App || !valid(&spec.title_key) {
                return Err(Error::Invalid);
            }
            if !seen.insert(&spec.id) {
                return Err(Error::Conflict);
            }
            if let InputSpec::One {
                kind,
                representation,
            } = &spec.input
                && (kind.as_str() != "audio" || representation != "audio/wav")
            {
                return Err(Error::Unsupported);
            }
        }
        let mut store = lock(&self.0.store);
        for (spec, _) in &specs_and_handlers {
            if store.handlers.keys().any(|key| {
                key.instance == *instance
                    && key.command == spec.id
                    && key.document.is_none()
                    && !old_targets.contains(key)
            }) {
                return Err(Error::Conflict);
            }
        }
        let count = u64::try_from(specs_and_handlers.len()).map_err(|_| Error::Unavailable)?;
        let _ = store
            .generation
            .checked_add(count)
            .ok_or(Error::Unavailable)?;

        let mut removed_handlers = Vec::with_capacity(old_targets.len());
        for old in old_targets {
            if let Some(handler) = store.handlers.remove(old) {
                removed_handlers.push(handler);
            }
            for epoch in store.epochs.values_mut() {
                epoch.revoke(Some(old));
                for record in epoch.requests.values().filter(|r| &r.call.target == old) {
                    if let Some(operation) = epoch.operations.get(&record.id) {
                        operation.lost();
                    }
                }
            }
        }

        let mut registrations = Vec::with_capacity(specs_and_handlers.len());
        for (spec, handler) in specs_and_handlers {
            store.generation += 1;
            let target = CommandRef {
                generation: store.generation,
                instance: instance.clone(),
                document: None,
                command: spec.id.clone(),
            };
            store.handlers.insert(target.clone(), Handler {
                spec: spec.clone(),
                enabled: true,
                handler,
            });
            registrations.push(Registration {
                shared: self.0.clone(),
                target,
                spec,
            });
        }
        drop(store);
        drop(removed_handlers);
        Ok(registrations)
    }

    /// Describes `object` through `source` using a host-minted [`DescribePermit`].
    /// Permission to describe an object never grants permission to open it.
    pub fn describe(
        &self,
        object: &ObjectRef,
        source: &dyn ObjectSource,
    ) -> Result<crate::Description, Error> {
        source.describe(&DescribePermit(object.clone()))
    }

    /// Bind approved intent to one caller, exact receiver and selected revision.
    /// Permission to describe an object does not grant permission to open it.
    pub fn offer(
        &self,
        client: &Client,
        registration: &Registration,
        object: ObjectRef,
        source: Arc<dyn ObjectSource>,
    ) -> Result<Grant, Error> {
        self.check_scope(client, registration)?;
        let InputSpec::One {
            kind,
            representation,
        } = &registration.spec.input
        else {
            return Err(Error::Invalid);
        };
        if object.kind != *kind {
            return Err(Error::Unsupported);
        }
        let description = source.describe(&DescribePermit(object.clone()))?;
        if !description.representations.contains(representation) {
            return Err(Error::Unsupported);
        }
        self.approve(client, registration, Some(object), Some(source))
    }

    pub fn offer_empty(
        &self,
        client: &Client,
        registration: &Registration,
    ) -> Result<Grant, Error> {
        self.check_scope(client, registration)?;
        if registration.spec.input != InputSpec::None {
            return Err(Error::Invalid);
        }
        self.approve(client, registration, None, None)
    }

    pub(crate) fn owns(&self, client: &Client) -> bool {
        Arc::ptr_eq(&self.0, &client.0.shared)
    }

    fn check_scope(&self, client: &Client, registration: &Registration) -> Result<(), Error> {
        if !self.owns(client) || !Arc::ptr_eq(&self.0, &registration.shared) {
            return Err(Error::Denied);
        }
        Ok(())
    }

    fn approve(
        &self,
        client: &Client,
        registration: &Registration,
        object: Option<ObjectRef>,
        source: Option<Arc<dyn ObjectSource>>,
    ) -> Result<Grant, Error> {
        let key = (registration.target(), object);
        let mut store = lock(&self.0.store);
        if !store.handlers.contains_key(&registration.target) {
            return Err(Error::Stale);
        }
        let epoch = store.epochs.get_mut(&client.0.id).ok_or(Error::Denied)?;
        if epoch.grants.contains_key(&key) {
            return Err(Error::Conflict);
        }
        let permission = Arc::new(Permission {
            revoked: Arc::new(AtomicBool::new(false)),
            used: AtomicBool::new(false),
            selection: Default::default(),
            search_id: Default::default(),
            source,
        });
        epoch
            .grants
            .insert(key.clone(), Arc::downgrade(&permission));
        Ok(Grant {
            session: Arc::downgrade(&client.0),
            key,
            permission,
        })
    }
}

/// Removing a registration invalidates all its targets and unredeemed grants.
pub struct Registration {
    shared: Arc<Shared>,
    target: CommandRef,
    spec: CommandSpec,
}

impl Registration {
    pub fn target(&self) -> CommandRef {
        self.target.clone()
    }

    pub fn set_enabled(&self, enabled: bool) {
        if let Some(handler) = lock(&self.shared.store).handlers.get_mut(&self.target) {
            handler.enabled = enabled;
        }
    }

    // An overlapping describe may still hold an Arc after its app exits.
    pub(crate) fn unregister(&self) {
        let mut store = lock(&self.shared.store);
        let Some(handler) = store.handlers.remove(&self.target) else {
            return;
        };
        for epoch in store.epochs.values_mut() {
            epoch.revoke(Some(&self.target));
            for record in epoch
                .requests
                .values()
                .filter(|r| r.call.target == self.target)
            {
                if let Some(operation) = epoch.operations.get(&record.id) {
                    operation.lost();
                }
            }
        }
        drop(store);
        drop(handler);
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.unregister();
    }
}

struct Permission {
    selection: std::sync::OnceLock<Box<crate::shelf::ResolveToken>>,
    search_id: std::sync::OnceLock<Uuid>,
    source: Option<Arc<dyn ObjectSource>>,
    revoked: Arc<AtomicBool>,
    used: AtomicBool,
}

/// Keep the grant alive through transfer. Drop to revoke future delivery.
pub struct Grant {
    session: Weak<Session>,
    key: (CommandRef, Option<ObjectRef>),
    permission: Arc<Permission>,
}

impl Grant {
    pub(crate) fn bind_selection(&self, token: crate::shelf::ResolveToken) {
        self.permission.selection.get_or_init(|| Box::new(token));
    }
}

// A weak reference to one exact grant. A later grant with the same key
// cannot revive a command row. Do not keep a client or an input alive.
pub(crate) struct SearchOffer {
    session: Weak<Session>,
    permission: Weak<Permission>,
}

impl SearchOffer {
    pub(crate) fn check(&self, target: &CommandRef) -> Result<(), Error> {
        let session = self.session.upgrade().ok_or(Error::Stale)?;
        let permission = self.permission.upgrade().ok_or(Error::Stale)?;
        let store = lock(&session.shared.store);
        if permission.revoked.load(Ordering::Acquire) || permission.used.load(Ordering::Acquire) {
            return Err(Error::Denied);
        }
        if !store
            .handlers
            .get(target)
            .is_some_and(|handler| handler.enabled)
        {
            return Err(Error::Disabled);
        }
        Ok(())
    }
}

impl Drop for Grant {
    fn drop(&mut self) {
        self.permission.revoked.store(true, Ordering::Release);
        if let Some(session) = self.session.upgrade()
            && let Some(epoch) = lock(&session.shared.store).epochs.get_mut(&session.id)
        {
            epoch.grants.remove(&self.key);
        }
    }
}

pub(crate) struct Redemption {
    pub(crate) object: ObjectRef,
    permission: Arc<Permission>,
    guard: ReadGuard,
    deadline: Instant,
    now: Clock,
}

impl Redemption {
    pub(crate) fn open(self) -> Result<BoundedReader, Error> {
        if (self.now)() >= self.deadline {
            return Err(Error::Stale);
        }
        let revoked = &self.permission.revoked;
        if revoked.load(Ordering::Acquire) || self.guard.stopped() {
            return Err(Error::Denied);
        }
        let source = self.permission.source.as_ref().ok_or(Error::Invalid)?;
        let mut reader = source.open(ReadOnce {
            object: self.object,
            operation: self.guard.id(),
        })?;
        if revoked.load(Ordering::Acquire) || self.guard.stopped() {
            return Err(Error::Denied);
        }
        reader.bind(revoked.clone(), self.guard);
        Ok(reader)
    }
}

struct Session {
    shared: Arc<Shared>,
    id: Uuid,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(mut epoch) = lock(&self.shared.store).epochs.remove(&self.id) {
            epoch.revoke(None);
            for operation in epoch.operations.values() {
                operation.detach();
            }
        }
    }
}

#[derive(Clone)]
pub struct Client(Arc<Session>);

impl Client {
    pub(crate) fn search_offer(
        &self,
        target: &CommandRef,
        object: Option<&ObjectRef>,
        selection: Option<&crate::shelf::ResolveToken>,
    ) -> Result<(Uuid, Uuid, String, SearchOffer), Error> {
        let store = lock(&self.0.shared.store);
        let epoch = store.epochs.get(&self.0.id).ok_or(Error::Denied)?;
        let key = (target.clone(), object.cloned());
        let weak = epoch.grants.get(&key).ok_or(Error::Denied)?;
        let permission = weak.upgrade().ok_or(Error::Denied)?;
        if permission.selection.get().map(Box::as_ref) != selection {
            return Err(Error::Stale);
        }
        let handler = store.handlers.get(target).ok_or(Error::Stale)?;
        let offer = SearchOffer {
            session: Arc::downgrade(&self.0),
            permission: weak.clone(),
        };
        Ok((
            self.0.id,
            *permission.search_id.get_or_init(Uuid::new_v4),
            handler.spec.title_key.clone(),
            offer,
        ))
    }

    fn operation(&self, id: OperationId) -> Result<Arc<Operation>, Error> {
        let store = lock(&self.0.shared.store);
        let epoch = store.epochs.get(&self.0.id).ok_or(Error::Denied)?;
        epoch.operations.get(&id).cloned().ok_or(Error::Denied)
    }

    fn offers(&self, object: Option<&ObjectRef>) -> Result<Vec<Offer>, Error> {
        let store = lock(&self.0.shared.store);
        let epoch = store.epochs.get(&self.0.id).ok_or(Error::Denied)?;
        let mut offers = Vec::new();
        for ((target, selected), weak) in &epoch.grants {
            if selected.as_ref() != object {
                continue;
            }
            let Some(permission) = weak.upgrade() else {
                continue;
            };
            if permission.revoked.load(Ordering::Acquire) || permission.used.load(Ordering::Acquire)
            {
                continue;
            }
            if let Some(handler) = store.handlers.get(target) {
                offers.push(Offer {
                    target: target.clone(),
                    spec: handler.spec.clone(),
                    enabled: handler.enabled,
                });
            }
        }
        offers
            .sort_by(|a, b| (&a.spec.title_key, &a.spec.id).cmp(&(&b.spec.title_key, &b.spec.id)));
        Ok(offers)
    }
}

impl DesktopClient for Client {
    fn discover(&self, object: &ObjectRef) -> Result<Vec<Offer>, Error> {
        self.offers(Some(object))
    }

    fn discover_empty(&self) -> Result<Vec<Offer>, Error> {
        self.offers(None)
    }

    fn invoke(&self, call: Invocation) -> Result<OperationId, Error> {
        let shared = &self.0.shared;
        let mut store = lock(&shared.store);
        let Store {
            handlers, epochs, ..
        } = &mut *store;
        let epoch = epochs.get_mut(&self.0.id).ok_or(Error::Denied)?;
        if let Some(record) = epoch.requests.get(&call.request) {
            return if record.call == call {
                Ok(record.id)
            } else {
                Err(Error::Conflict)
            };
        }
        let handler = handlers.get(&call.target).ok_or(Error::Stale)?;
        let permission = epoch
            .grants
            .get(&(call.target.clone(), call.object.clone()))
            .and_then(Weak::upgrade)
            .ok_or(Error::Denied)?;
        if permission.revoked.load(Ordering::Acquire) || permission.used.load(Ordering::Acquire) {
            return Err(Error::Denied);
        }
        if !handler.enabled {
            return Err(Error::Disabled);
        }
        if epoch.requests.len() >= REQUEST_LIMIT {
            return Err(Error::Busy);
        }
        permission.used.store(true, Ordering::Release);
        let operation = Operation::new();
        let reporter = Reporter::new(operation.clone());
        let handler = handler.handler.clone();
        let input = AdmittedInput(call.object.clone().map(|object| Redemption {
            object,
            permission,
            guard: operation.read_guard(),
            deadline: (shared.now)() + REDEEM_WITHIN,
            now: shared.now.clone(),
        }));
        epoch.operations.insert(reporter.id(), operation);
        epoch.requests.insert(call.request.clone(), Record {
            call,
            id: reporter.id(),
        });
        drop(store);
        if let Err(code) = handler.start(input, reporter.clone()) {
            reporter.fail(code);
        }
        Ok(reporter.id())
    }

    fn status(&self, id: OperationId) -> Result<Snapshot, Error> {
        Ok(self.operation(id)?.snapshot())
    }

    fn cancel(&self, id: OperationId) -> Result<Snapshot, Error> {
        Ok(self.operation(id)?.cancel())
    }

    fn watch(&self, id: OperationId, after: Sequence) -> Result<Subscription, Error> {
        Ok(Subscription::new(self.operation(id)?, after))
    }
}
