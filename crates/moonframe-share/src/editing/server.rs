//! A single QUIC listener for all editor invitations. The listener
//! dispatches by dial key. Only a per-grant authenticated tunnel can edit.

use {
    crate::{
        Relay,
        editing::{Error, Host, link::signing_key, wire::DEADLINE},
    },
    moonframe_sync::provider::editing::Invitations,
    sheprd_relay::{
        Endpoint, RouteId,
        client::{self, Incoming, Listener},
        wire::Key,
    },
    std::{
        collections::BTreeMap,
        sync::{Arc, Mutex, Weak},
        time::Duration,
    },
    tokio::{
        sync::{Mutex as AsyncMutex, mpsc, oneshot, watch},
        task::JoinSet,
        time::{Instant, sleep_until, timeout},
    },
};

pub(super) const OPEN_TIMEOUT: Duration = Duration::from_secs(30);
const CONTROL_BURST: u32 = 16;
const CONTROL_INTERVAL: Duration = Duration::from_secs(1);

/// A failed shutdown cannot establish that the relay applied the final empty list.
/// Keep these diagnostics independent of keys, endpoints and invitation data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevocationError {
    // keep-sorted start
    DispatcherStopped,
    RelayUnavailable,
    TimedOut,
    // keep-sorted end
}

type Dials = mpsc::Sender<Incoming>;
type Slot = watch::Sender<()>;

struct Registration {
    key: Key,
    incoming: Dials,
    slot: watch::Receiver<()>,
    ready: oneshot::Sender<()>,
}

type DocLock = Arc<AsyncMutex<()>>;
type DocLocks = Mutex<BTreeMap<(String, String), Weak<AsyncMutex<()>>>>;

/// An owner can invite multiple editors without consuming a relay listener
/// for each one. Each [`Host`] keeps the listener alive until its session ends.
pub struct Server {
    pub(super) endpoint: Endpoint,
    pub(super) route: RouteId,
    register: mpsc::Sender<Registration>,
    locks: DocLocks,
    dispatcher: tokio::task::JoinHandle<Result<(), RevocationError>>,
}

impl Server {
    /// Use [`Relay::public`] or only the owner's configured, pinned relay.
    /// An editing route has no dependency on the relay's browser viewer.
    pub async fn listen(relays: Vec<Relay>) -> Result<Self, Error> {
        let attempts = relays.into_iter().map(|relay| async move {
            let conn = crate::editing::retry::connect(|| {
                client::reach_listen(&relay.endpoint, Some(relay.pin), false)
            })
            .await?;
            Self::start(relay.endpoint, conn).await
        });
        Self::first_available(attempts, OPEN_TIMEOUT).await
    }

    // Reserve time for each remaining relay. Fast failures leave the unused
    // budget to later attempts, and a single private relay gets the full budget.
    pub(super) async fn first_available(
        mut attempts: impl ExactSizeIterator<Item = impl Future<Output = Result<Self, Error>>>,
        budget: Duration,
    ) -> Result<Self, Error> {
        let deadline = Instant::now() + budget;
        let mut last = Error::Setup;
        while let Some(attempt) = attempts.next() {
            let count = u32::try_from(attempts.len() + 1).map_err(|_| Error::Setup)?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::Timeout);
            }
            last = match timeout(remaining / count, attempt).await {
                Ok(Ok(server)) => return Ok(server),
                Ok(Err(error)) => error,
                Err(_) => Error::Timeout,
            };
        }
        Err(last)
    }

    pub(super) async fn start(endpoint: Endpoint, conn: quinn::Connection) -> Result<Self, Error> {
        let key = signing_key()?;
        let listener = timeout(DEADLINE, Listener::listen(conn, &key, &[]))
            .await
            .map_err(|_| Error::Timeout)??;
        let route = listener.route();
        let (register, registrations) = mpsc::channel(sheprd_share::MAX_GRANTS);
        let dispatcher = tokio::spawn(dispatch(listener, registrations));
        Ok(Self {
            endpoint,
            route,
            register,
            dispatcher,
            locks: Mutex::new(BTreeMap::new()),
        })
    }

    /// Grant exactly one editor access to one existing shared document.
    pub async fn invite(
        &self,
        invitations: &Invitations,
        owner: &str,
        doc: &str,
        lifetime: Duration,
    ) -> Result<Host, Error> {
        let (grant, editor) = crate::editing::open(invitations, owner, doc, lifetime).await?;
        Host::listen(grant, editor, owner, doc, self, lifetime).await
    }

    pub(super) fn doc_lock(&self, owner: &str, doc: &str) -> DocLock {
        let mut locks = self
            .locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        locks.retain(|_, lock| lock.strong_count() > 0);
        let key = (owner.to_owned(), doc.to_owned());
        if let Some(lock) = locks.get(&key).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(AsyncMutex::new(()));
        locks.insert(key, Arc::downgrade(&lock));
        lock
    }

    /// Let the relay acknowledge the last revocation before the private runtime exits.
    pub(super) async fn finish(mut self) -> Result<(), RevocationError> {
        drop(self.register);
        match timeout(DEADLINE, &mut self.dispatcher).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(RevocationError::DispatcherStopped),
            Err(_) => {
                self.dispatcher.abort();
                Err(RevocationError::TimedOut)
            },
        }
    }

    pub(super) async fn closed(&self) {
        self.register.closed().await;
    }

    pub(super) async fn register(&self, key: Key) -> Result<(Mailbox, Slot), Error> {
        let (incoming, dials) = mpsc::channel(4);
        let (slot_tx, slot) = watch::channel(());
        let (ready, wait) = oneshot::channel();
        self.register
            .try_send(Registration {
                key,
                incoming,
                slot,
                ready,
            })
            .map_err(|_| Error::Closed)?;
        timeout(DEADLINE, wait)
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::Closed)?;
        Ok((
            Mailbox {
                dials,
                _keep: self.register.clone(),
            },
            slot_tx,
        ))
    }
}

pub(super) struct Mailbox {
    pub dials: mpsc::Receiver<Incoming>,
    _keep: mpsc::Sender<Registration>,
}

fn accept_registration(
    active: &mut BTreeMap<Key, (Dials, watch::Receiver<()>)>,
    ended: &mut JoinSet<Key>,
    notify: &mut Vec<oneshot::Sender<()>>,
    reg: Registration,
) -> bool {
    let before = active.len();
    active.retain(|_, (tx, slot)| !tx.is_closed() && slot.has_changed().is_ok());
    let pruned = active.len() != before;
    if active.len() >= sheprd_share::MAX_GRANTS
        || reg.ready.is_closed()
        || active.contains_key(&reg.key)
    {
        return pruned;
    }
    let key = reg.key;
    let mut slot = reg.slot.clone();
    active.insert(key, (reg.incoming.clone(), reg.slot));
    ended.spawn(async move {
        tokio::select! {
            _ = reg.incoming.closed() => {},
            _ = slot.changed() => {},
        }
        key
    });
    notify.push(reg.ready);
    true
}

async fn dispatch(
    mut listener: Listener,
    mut registrations: mpsc::Receiver<Registration>,
) -> Result<(), RevocationError> {
    let mut active = BTreeMap::<Key, (Dials, watch::Receiver<()>)>::new();
    let mut ended = JoinSet::new();
    let mut headers = JoinSet::<Option<Incoming>>::new();
    let mut control_tokens = CONTROL_BURST;
    let mut control_updated = Instant::now();
    loop {
        // Only a registration or removal needs to change the relay allowlist.
        let mut notify = Vec::new();
        let changed = tokio::select! {
            biased;
            _ = listener.closed() => return Err(RevocationError::RelayUnavailable),
            Some(result) = ended.join_next() => {
                let key = result.map_err(|_| RevocationError::DispatcherStopped)?;
                active.remove(&key).is_some()
            }
            next = registrations.recv() => {
                match next {
                    Some(reg) => accept_registration(&mut active, &mut ended, &mut notify, reg),
                    None if active.is_empty() => return Ok(()),
                    None => {
                        active.clear();
                        true
                    },
                }
            }
            Some(result) = headers.join_next() => {
                if let Ok(Some(dial)) = result && let Some((tx, _)) = active.get(&dial.key) {
                    let _ = tx.try_send(dial);
                }
                false
            }
            pending = listener.next_stream(), if headers.len() < 4 => {
                let pending = pending.map_err(|_| RevocationError::RelayUnavailable)?;
                headers.spawn(async move { timeout(DEADLINE, pending.incoming()).await.ok()?.ok() });
                false
            }
        };
        if !changed {
            continue;
        }
        // Respect the relay's listener control-message bucket (16 burst, 1/s)
        // so rapid invite/revoke churn never triggers Status::Limited strikes.
        let now = Instant::now();
        let refilled = u32::try_from(now.saturating_duration_since(control_updated).as_secs())
            .unwrap_or(CONTROL_BURST);
        if refilled > 0 {
            control_tokens = control_tokens.saturating_add(refilled).min(CONTROL_BURST);
            control_updated = if control_tokens == CONTROL_BURST {
                now
            } else {
                control_updated + CONTROL_INTERVAL * refilled
            };
        }
        if control_tokens == 0 {
            let ready_at = control_updated + CONTROL_INTERVAL;
            tokio::select! {
                biased;
                _ = listener.closed() => return Err(RevocationError::RelayUnavailable),
                () = sleep_until(ready_at) => {},
            }
            control_updated = ready_at;
        } else {
            control_tokens -= 1;
        }
        while let Some(result) = ended.try_join_next() {
            let key = result.map_err(|_| RevocationError::DispatcherStopped)?;
            active.remove(&key);
        }
        while let Ok(reg) = registrations.try_recv() {
            accept_registration(&mut active, &mut ended, &mut notify, reg);
        }
        let keys = active.keys().copied().collect();
        timeout(DEADLINE, listener.set_dial_keys(keys))
            .await
            .map_err(|_| RevocationError::TimedOut)?
            .map_err(|_| RevocationError::RelayUnavailable)?;
        for ready in notify {
            let _ = ready.send(());
        }
    }
}
