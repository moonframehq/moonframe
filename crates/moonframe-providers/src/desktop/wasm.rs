//! Per-loaded-instance host capabilities `desktop.objects` and `desktop.actions`
//! over the unchanged WIT `host-call` import.
//!
//! Each authorized provider load receives a private [`DesktopBinding`] bound to
//! its monotonic instance epoch. Aliases never carry paths, raw permits or host
//! identities, and expire immediately on unload, reload or revocation.

mod protocol;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
mod watch;

use {
    crate::{Bounds, Caller, Capabilities, capability::DispatchContext},
    moonframe_desktop::{
        CommandRef, DesktopClient, Error, Grant, InputSpec, Invocation, ObjectRef, ObjectSource,
        OperationId, Registry, RequestId,
    },
    protocol::{
        DescriptionPayload, DiscoverPayload, OfferPayload, SnapshotPayload, UnwatchPayload,
        WatchPayload, err_json, ok_json, parse_describe, parse_discover, parse_invoke, parse_op,
        parse_unwatch, parse_watch, valid_id,
    },
    std::{
        collections::{BTreeMap, VecDeque},
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    },
    watch::{ActiveWatch, WatchSpawn},
};

/// Manifest capability name for describing authorized desktop objects.
pub const OBJECTS_CAPABILITY: &str = crate::capability::DESKTOP_OBJECTS;
/// Manifest capability name for discovering, invoking and watching desktop actions.
pub const ACTIONS_CAPABILITY: &str = crate::capability::DESKTOP_ACTIONS;
/// Maximum control JSON payload size for desktop host-calls (64 KiB).
pub const CONTROL_LIMIT: usize = protocol::CONTROL_LIMIT;

const HOST_CALL_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_OBJECTS: usize = 256;
const MAX_OFFERS: usize = 1024;
const MAX_OPS: usize = 1024;
const MAX_WATCHES: usize = 32;
const MAX_CLOSED_WATCHES: usize = 256;

#[derive(Clone)]
struct BoundObject {
    registry: Registry,
    object: ObjectRef,
    source: Arc<dyn ObjectSource>,
}

/// A private, per-loaded-instance desktop binding issued by the trusted host.
///
/// Holds a session-scoped [`DesktopClient`] and explicitly granted object
/// aliases. Never serialized; dropped when the provider instance unloads,
/// reloads or stops.
pub struct DesktopBinding {
    client: Arc<dyn DesktopClient>,
    objects: BTreeMap<String, BoundObject>,
    grants: Vec<Grant>,
}

impl DesktopBinding {
    /// Creates an empty binding backed by an authenticated session `client`.
    pub fn new(client: impl DesktopClient + 'static) -> Self {
        Self::from_arc(Arc::new(client))
    }

    /// Creates an empty binding from a shared [`DesktopClient`].
    pub fn from_arc(client: Arc<dyn DesktopClient>) -> Self {
        Self {
            client,
            objects: BTreeMap::new(),
            grants: Vec::new(),
        }
    }

    /// Keeps `grant` alive for this loaded instance's lifetime so unloading or
    /// reloading revokes it automatically.
    pub fn keep_grant(&mut self, grant: Grant) {
        self.grants.push(grant);
    }

    /// Binds one authorized object under a specific opaque `alias`.
    pub fn bind_object(
        &mut self,
        alias: impl Into<String>,
        registry: &Registry,
        object: ObjectRef,
        source: Arc<dyn ObjectSource>,
    ) -> Result<(), Error> {
        let alias = alias.into();
        if !valid_id(&alias) {
            return Err(Error::Invalid);
        }
        if self.objects.contains_key(&alias) {
            return Err(Error::Conflict);
        }
        if self.objects.len() >= MAX_OBJECTS {
            return Err(Error::Busy);
        }
        self.objects.insert(alias, BoundObject {
            registry: registry.clone(),
            object,
            source,
        });
        Ok(())
    }

    /// Binds one authorized object under a fresh host-random opaque alias.
    pub fn grant_object(
        &mut self,
        registry: &Registry,
        object: ObjectRef,
        source: Arc<dyn ObjectSource>,
    ) -> Result<String, Error> {
        let alias = format!("obj-{}", RequestId::random());
        self.bind_object(alias.clone(), registry, object, source)?;
        Ok(alias)
    }
}

type Binder = Arc<dyn Fn(&Caller) -> Option<DesktopBinding> + Send + Sync>;

struct InstanceSession {
    provider: String,
    binding: DesktopBinding,
    /// Opaque offer alias -> `(object_alias, target)`.
    offers_by_alias: BTreeMap<String, (String, CommandRef)>,
    offers_by_key: BTreeMap<(String, CommandRef), String>,
    /// Opaque operation alias <-> `OperationId`.
    ops_by_alias: BTreeMap<String, OperationId>,
    ops_by_id: BTreeMap<OperationId, String>,
    /// Active watches owned by this instance epoch.
    watches: BTreeMap<String, ActiveWatch>,
    /// Bounded history of subscriptions owned by this epoch that already closed.
    closed_watches: VecDeque<String>,
}

impl InstanceSession {
    fn new(provider: String, binding: DesktopBinding) -> Self {
        Self {
            provider,
            binding,
            offers_by_alias: BTreeMap::new(),
            offers_by_key: BTreeMap::new(),
            ops_by_alias: BTreeMap::new(),
            ops_by_id: BTreeMap::new(),
            watches: BTreeMap::new(),
            closed_watches: VecDeque::new(),
        }
    }

    fn offer_alias(&mut self, object_alias: &str, target: &CommandRef) -> Result<String, Error> {
        let key = (object_alias.to_owned(), target.clone());
        if let Some(existing) = self.offers_by_key.get(&key) {
            return Ok(existing.clone());
        }
        if self.offers_by_alias.len() >= MAX_OFFERS {
            return Err(Error::Busy);
        }
        let alias = format!("offer-{}", RequestId::random());
        self.offers_by_alias.insert(alias.clone(), key.clone());
        self.offers_by_key.insert(key, alias.clone());
        Ok(alias)
    }

    fn op_alias(&mut self, id: OperationId) -> Result<String, Error> {
        if let Some(existing) = self.ops_by_id.get(&id) {
            return Ok(existing.clone());
        }
        if self.ops_by_alias.len() >= MAX_OPS {
            return Err(Error::Busy);
        }
        let alias = format!("op-{}", RequestId::random());
        self.ops_by_alias.insert(alias.clone(), id);
        self.ops_by_id.insert(id, alias.clone());
        Ok(alias)
    }

    fn mark_watch_closed(&mut self, subscription_id: &str) {
        if self.closed_watches.iter().any(|s| s == subscription_id) {
            return;
        }
        if self.closed_watches.len() >= MAX_CLOSED_WATCHES {
            self.closed_watches.pop_front();
        }
        self.closed_watches.push_back(subscription_id.to_owned());
    }
}

struct SharedState {
    available: AtomicBool,
    bind: Option<Binder>,
    instances: Mutex<BTreeMap<u64, InstanceSession>>,
}

impl SharedState {
    fn is_epoch_active(&self, epoch: u64) -> bool {
        self.available.load(Ordering::Acquire)
            && self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains_key(&epoch)
    }

    fn detach(&self, epoch: u64) {
        let removed = self
            .instances
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&epoch);
        drop(removed);
    }

    fn revoke_all(&self) {
        self.available.store(false, Ordering::Release);
        let drained: BTreeMap<u64, InstanceSession> = {
            let mut guard = self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };
        drop(drained);
    }

    fn ensure_session(&self, caller: &Caller, dispatch: &DispatchContext) -> Result<(), Error> {
        if !self.available.load(Ordering::Acquire) || !dispatch.is_active() {
            return Err(Error::Unavailable);
        }
        {
            let guard = self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(session) = guard.get(&dispatch.epoch) {
                return if session.provider == caller.provider {
                    Ok(())
                } else {
                    Err(Error::Denied)
                };
            }
        }
        let Some(bind) = &self.bind else {
            return Err(Error::Unavailable);
        };
        let binding = bind(caller).ok_or(Error::Denied)?;
        let mut guard = self
            .instances
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !self.available.load(Ordering::Acquire) || !dispatch.is_active() {
            drop(guard);
            drop(binding);
            return Err(Error::Unavailable);
        }
        if let Some(session) = guard.get(&dispatch.epoch) {
            let ok = session.provider == caller.provider;
            drop(guard);
            drop(binding);
            return if ok {
                Ok(())
            } else {
                Err(Error::Denied)
            };
        }
        guard.insert(
            dispatch.epoch,
            InstanceSession::new(caller.provider.clone(), binding),
        );
        Ok(())
    }

    fn finish_watch(&self, epoch: u64, subscription_id: &str) {
        let mut guard = self
            .instances
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(session) = guard.get_mut(&epoch) {
            let removed = session.watches.remove(subscription_id);
            if removed.is_some() {
                session.mark_watch_closed(subscription_id);
            }
            drop(guard);
            drop(removed);
        }
    }

    fn call_objects(
        self: &Arc<Self>,
        caller: &Caller,
        dispatch: Option<&DispatchContext>,
        method: &str,
        args: &str,
    ) -> Result<String, String> {
        if method != "describe" {
            return err_json(Error::Unsupported);
        }
        let parsed = match parse_describe(args) {
            Ok(parsed) => parsed,
            Err(code) => return err_json(code),
        };
        let Some(dispatch) = dispatch else {
            return err_json(Error::Unavailable);
        };
        if let Err(code) = self.ensure_session(caller, dispatch) {
            return err_json(code);
        }
        let bound = {
            let guard = self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard
                .get(&dispatch.epoch)
                .and_then(|session| session.binding.objects.get(&parsed.object).cloned())
        };
        let Some(bound) = bound else {
            return err_json(Error::Denied);
        };
        let description = match bound.registry.describe(&bound.object, &*bound.source) {
            Ok(description) => description,
            Err(code) => return err_json(code),
        };
        ok_json(DescriptionPayload {
            kind: bound.object.kind.as_str().to_owned(),
            label: description.label,
            representations: description.representations,
        })
    }

    fn call_actions(
        self: &Arc<Self>,
        caller: &Caller,
        dispatch: Option<&DispatchContext>,
        method: &str,
        args: &str,
    ) -> Result<String, String> {
        match method {
            "discover" => self.handle_discover(caller, dispatch, args),
            "invoke" => self.handle_invoke(caller, dispatch, args),
            "status" => self.handle_status(caller, dispatch, args),
            "cancel" => self.handle_cancel(caller, dispatch, args),
            "watch" => self.handle_watch(caller, dispatch, args),
            "unwatch" => self.handle_unwatch(caller, dispatch, args),
            _ => err_json(Error::Unsupported),
        }
    }

    fn handle_discover(
        &self,
        caller: &Caller,
        dispatch: Option<&DispatchContext>,
        args: &str,
    ) -> Result<String, String> {
        let parsed = match parse_discover(args) {
            Ok(parsed) => parsed,
            Err(code) => return err_json(code),
        };
        let Some(dispatch) = dispatch else {
            return err_json(Error::Unavailable);
        };
        if let Err(code) = self.ensure_session(caller, dispatch) {
            return err_json(code);
        }
        let lookup = {
            let guard = self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.get(&dispatch.epoch).and_then(|session| {
                let bound = session.binding.objects.get(&parsed.object)?;
                Some((session.binding.client.clone(), bound.object.clone()))
            })
        };
        let Some((client, object)) = lookup else {
            return err_json(Error::Denied);
        };
        let offers = match client.discover(&object) {
            Ok(offers) => offers,
            Err(code) => return err_json(code),
        };
        let mut guard = self
            .instances
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(session) = guard.get_mut(&dispatch.epoch) else {
            return err_json(Error::Unavailable);
        };
        let mut items = Vec::with_capacity(offers.len());
        for offer in offers {
            let alias = match session.offer_alias(&parsed.object, &offer.target) {
                Ok(alias) => alias,
                Err(code) => return err_json(code),
            };
            let representation = match offer.spec.input {
                InputSpec::None => None,
                InputSpec::One { representation, .. } => Some(representation),
            };
            items.push(OfferPayload {
                offer: alias,
                title_key: offer.spec.title_key,
                availability: if offer.enabled {
                    "enabled"
                } else {
                    "disabled"
                },
                representation,
            });
        }
        drop(guard);
        ok_json(DiscoverPayload { offers: items })
    }

    fn handle_invoke(
        &self,
        caller: &Caller,
        dispatch: Option<&DispatchContext>,
        args: &str,
    ) -> Result<String, String> {
        let parsed = match parse_invoke(args) {
            Ok(parsed) => parsed,
            Err(code) => return err_json(code),
        };
        let Some(dispatch) = dispatch else {
            return err_json(Error::Unavailable);
        };
        if let Err(code) = self.ensure_session(caller, dispatch) {
            return err_json(code);
        }
        let lookup = {
            let guard = self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.get(&dispatch.epoch).and_then(|session| {
                let bound = session.binding.objects.get(&parsed.object)?;
                let (offer_object, target) = session.offers_by_alias.get(&parsed.offer)?;
                if offer_object != &parsed.object {
                    return None;
                }
                Some((
                    session.binding.client.clone(),
                    target.clone(),
                    bound.object.clone(),
                ))
            })
        };
        let Some((client, target, object)) = lookup else {
            return err_json(Error::Denied);
        };
        let op_id = match client.invoke(Invocation {
            request: parsed.request,
            target,
            object: Some(object),
        }) {
            Ok(id) => id,
            Err(code) => return err_json(code),
        };
        let snapshot = match client.status(op_id) {
            Ok(snapshot) => snapshot,
            Err(code) => return err_json(code),
        };
        let alias = {
            let mut guard = self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(session) = guard.get_mut(&dispatch.epoch) else {
                return err_json(Error::Unavailable);
            };
            match session.op_alias(op_id) {
                Ok(alias) => alias,
                Err(code) => return err_json(code),
            }
        };
        ok_json(SnapshotPayload::from_snapshot(alias, &snapshot))
    }

    fn handle_status(
        &self,
        caller: &Caller,
        dispatch: Option<&DispatchContext>,
        args: &str,
    ) -> Result<String, String> {
        let parsed = match parse_op(args) {
            Ok(parsed) => parsed,
            Err(code) => return err_json(code),
        };
        let Some(dispatch) = dispatch else {
            return err_json(Error::Unavailable);
        };
        if let Err(code) = self.ensure_session(caller, dispatch) {
            return err_json(code);
        }
        let Some((client, op_id)) = self.lookup_op(dispatch.epoch, &parsed.op) else {
            return err_json(Error::Denied);
        };
        let snapshot = match client.status(op_id) {
            Ok(snapshot) => snapshot,
            Err(code) => return err_json(code),
        };
        ok_json(SnapshotPayload::from_snapshot(parsed.op, &snapshot))
    }

    fn handle_cancel(
        &self,
        caller: &Caller,
        dispatch: Option<&DispatchContext>,
        args: &str,
    ) -> Result<String, String> {
        let parsed = match parse_op(args) {
            Ok(parsed) => parsed,
            Err(code) => return err_json(code),
        };
        let Some(dispatch) = dispatch else {
            return err_json(Error::Unavailable);
        };
        if let Err(code) = self.ensure_session(caller, dispatch) {
            return err_json(code);
        }
        let Some((client, op_id)) = self.lookup_op(dispatch.epoch, &parsed.op) else {
            return err_json(Error::Denied);
        };
        let snapshot = match client.cancel(op_id) {
            Ok(snapshot) => snapshot,
            Err(code) => return err_json(code),
        };
        ok_json(SnapshotPayload::from_snapshot(parsed.op, &snapshot))
    }

    fn handle_watch(
        self: &Arc<Self>,
        caller: &Caller,
        dispatch: Option<&DispatchContext>,
        args: &str,
    ) -> Result<String, String> {
        let parsed = match parse_watch(args) {
            Ok(parsed) => parsed,
            Err(code) => return err_json(code),
        };
        let Some(dispatch) = dispatch else {
            return err_json(Error::Unavailable);
        };
        if let Err(code) = self.ensure_session(caller, dispatch) {
            return err_json(code);
        }
        let lookup = {
            let guard = self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            match guard.get(&dispatch.epoch) {
                None => Err(Error::Unavailable),
                Some(session) => match session.ops_by_alias.get(&parsed.op).copied() {
                    None => Err(Error::Denied),
                    Some(_) if session.watches.len() >= MAX_WATCHES => Err(Error::Busy),
                    Some(op_id) => Ok((session.binding.client.clone(), op_id)),
                },
            }
        };
        let (client, op_id) = match lookup {
            Ok(pair) => pair,
            Err(code) => return err_json(code),
        };
        let snapshot = match client.status(op_id) {
            Ok(snapshot) => snapshot,
            Err(code) => return err_json(code),
        };
        let mut subscription = match client.watch(op_id, parsed.after) {
            Ok(subscription) => subscription,
            Err(code) => return err_json(code),
        };
        let subscription_id = format!("sub-{}", RequestId::random());
        let (active_watch, watch_active, queue) = ActiveWatch::new(subscription.canceller());
        {
            let mut guard = self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(session) = guard.get_mut(&dispatch.epoch) else {
                return err_json(Error::Unavailable);
            };
            if !self.available.load(Ordering::Acquire) || !dispatch.is_active() {
                return err_json(Error::Unavailable);
            }
            if session.watches.len() >= MAX_WATCHES {
                return err_json(Error::Busy);
            }
            session
                .watches
                .insert(subscription_id.clone(), active_watch);
        }
        let state_check = self.clone();
        let state_finish = self.clone();
        if let Err(problem) = watch::spawn(WatchSpawn {
            subscription_id: subscription_id.clone(),
            op_alias: parsed.op.clone(),
            subscription,
            dispatch: dispatch.clone(),
            watch_active,
            queue,
            is_epoch_active: Arc::new(move |epoch| state_check.is_epoch_active(epoch)),
            on_finish: Box::new(move |epoch, sub_id| state_finish.finish_watch(epoch, sub_id)),
        }) {
            self.finish_watch(dispatch.epoch, &subscription_id);
            return Err(problem);
        }
        ok_json(WatchPayload {
            subscription: subscription_id,
            snapshot: SnapshotPayload::from_snapshot(parsed.op, &snapshot),
        })
    }

    fn handle_unwatch(
        &self,
        caller: &Caller,
        dispatch: Option<&DispatchContext>,
        args: &str,
    ) -> Result<String, String> {
        let parsed = match parse_unwatch(args) {
            Ok(parsed) => parsed,
            Err(code) => return err_json(code),
        };
        let Some(dispatch) = dispatch else {
            return err_json(Error::Unavailable);
        };
        if let Err(code) = self.ensure_session(caller, dispatch) {
            return err_json(code);
        }
        enum Outcome {
            Closed(ActiveWatch),
            AlreadyClosed,
            Denied,
        }
        let outcome = {
            let mut guard = self
                .instances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            match guard.get_mut(&dispatch.epoch) {
                None => return err_json(Error::Unavailable),
                Some(session) => {
                    if let Some(watch) = session.watches.remove(&parsed.subscription) {
                        session.mark_watch_closed(&parsed.subscription);
                        Outcome::Closed(watch)
                    } else if session
                        .closed_watches
                        .iter()
                        .any(|id| id == &parsed.subscription)
                    {
                        Outcome::AlreadyClosed
                    } else {
                        Outcome::Denied
                    }
                },
            }
        };
        match outcome {
            Outcome::Closed(watch) => {
                watch.stop();
                ok_json(UnwatchPayload { closed: true })
            },
            Outcome::AlreadyClosed => ok_json(UnwatchPayload { closed: false }),
            Outcome::Denied => err_json(Error::Denied),
        }
    }

    fn lookup_op(&self, epoch: u64, alias: &str) -> Option<(Arc<dyn DesktopClient>, OperationId)> {
        let guard = self
            .instances
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let session = guard.get(&epoch)?;
        let op_id = *session.ops_by_alias.get(alias)?;
        Some((session.binding.client.clone(), op_id))
    }
}

/// Host-installed registration for `desktop.objects` and `desktop.actions`.
#[derive(Clone)]
pub struct DesktopCapabilities {
    state: Arc<SharedState>,
}

impl DesktopCapabilities {
    /// Creates desktop capabilities backed by a trusted host binder that issues
    /// one private [`DesktopBinding`] per authorized loaded provider instance.
    pub fn new(bind: impl Fn(&Caller) -> Option<DesktopBinding> + Send + Sync + 'static) -> Self {
        Self {
            state: Arc::new(SharedState {
                available: AtomicBool::new(true),
                bind: Some(Arc::new(bind)),
                instances: Mutex::default(),
            }),
        }
    }

    /// Creates desktop capabilities representing an absent desktop service:
    /// valid v1 calls answer with typed `unavailable`.
    pub fn unavailable() -> Self {
        Self {
            state: Arc::new(SharedState {
                available: AtomicBool::new(false),
                bind: None,
                instances: Mutex::default(),
            }),
        }
    }

    /// Revokes every active instance binding, cancels all watchers and marks
    /// the desktop service unavailable.
    pub fn revoke_all(&self) {
        self.state.revoke_all();
    }
}

impl Capabilities {
    /// Registers the optional `desktop.objects` and `desktop.actions`
    /// capabilities with 64 KiB control bounds and per-load epoch cleanup.
    pub fn register_desktop(&mut self, desktop: DesktopCapabilities) -> Result<(), String> {
        let bounds = Bounds {
            max_bytes: CONTROL_LIMIT,
            timeout: HOST_CALL_TIMEOUT,
        };
        let objects_state = desktop.state.clone();
        let actions_state = desktop.state.clone();
        let detach_state = desktop.state;
        self.register_scoped_pair(
            (
                OBJECTS_CAPABILITY,
                Arc::new(move |caller, dispatch, method, args, _| {
                    objects_state.call_objects(caller, dispatch, method, args)
                }),
                bounds,
            ),
            (
                ACTIONS_CAPABILITY,
                Arc::new(move |caller, dispatch, method, args, _| {
                    actions_state.call_actions(caller, dispatch, method, args)
                }),
                bounds,
            ),
            Arc::new(move |epoch| detach_state.detach(epoch)),
        )
    }
}
