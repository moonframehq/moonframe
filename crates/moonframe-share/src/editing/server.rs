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
        sync::{Mutex as AsyncMutex, mpsc, oneshot},
        task::JoinSet,
        time::timeout,
    },
};

type Dials = mpsc::Sender<Incoming>;

struct Registration {
    key: Key,
    incoming: Dials,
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
}

impl Server {
    /// Use [`Relay::public`] or only the owner's configured, pinned relay.
    /// An editing route has no dependency on the relay's browser viewer.
    pub async fn listen(relays: Vec<Relay>) -> Result<Self, Error> {
        let mut last = Error::Setup;
        for relay in relays {
            let result = async {
                let conn = client::reach_listen(&relay.endpoint, Some(relay.pin), false).await?;
                Self::start(relay.endpoint, conn).await
            }
            .await;
            match result {
                Ok(server) => return Ok(server),
                Err(error) => last = error,
            }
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
        tokio::spawn(dispatch(listener, registrations));
        Ok(Self {
            endpoint,
            route,
            register,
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

    pub(super) async fn register(&self, key: Key) -> Result<Mailbox, Error> {
        let (incoming, dials) = mpsc::channel(2);
        let (ready, wait) = oneshot::channel();
        self.register
            .try_send(Registration {
                key,
                incoming,
                ready,
            })
            .map_err(|_| Error::Closed)?;
        timeout(DEADLINE, wait)
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::Closed)?;
        Ok(Mailbox {
            dials,
            _keep: self.register.clone(),
        })
    }
}

pub(super) struct Mailbox {
    pub dials: mpsc::Receiver<Incoming>,
    _keep: mpsc::Sender<Registration>,
}

async fn dispatch(mut listener: Listener, mut registrations: mpsc::Receiver<Registration>) {
    let mut active = BTreeMap::<Key, Dials>::new();
    let mut ended = JoinSet::new();
    let mut headers = JoinSet::<Option<Incoming>>::new();
    loop {
        // Only a registration or removal needs to change the relay allowlist.
        let notify = tokio::select! {
            biased;
            _ = listener.closed() => return,
            Some(result) = ended.join_next() => {
                let Ok(key) = result else { return };
                active.remove(&key);
                None
            }
            next = registrations.recv() => {
                let Some(reg) = next else { return };
                if active.len() >= sheprd_share::MAX_GRANTS || reg.ready.is_closed() || active.contains_key(&reg.key) {
                    continue;
                }
                let key = reg.key;
                active.insert(key, reg.incoming.clone());
                ended.spawn(async move {
                    reg.incoming.closed().await;
                    key
                });
                Some(reg.ready)
            }
            Some(result) = headers.join_next() => {
                if let Ok(Some(dial)) = result && let Some(tx) = active.get(&dial.key) {
                    let _ = tx.try_send(dial);
                }
                continue;
            }
            pending = listener.next_stream(), if headers.len() < 4 => {
                let Ok(pending) = pending else { return };
                headers.spawn(async move { timeout(DEADLINE, pending.incoming()).await.ok()?.ok() });
                continue;
            }
        };
        let keys = active.keys().copied().collect();
        if !matches!(
            timeout(DEADLINE, listener.set_dial_keys(keys)).await,
            Ok(Ok(()))
        ) {
            return;
        }
        if let Some(ready) = notify {
            let _ = ready.send(());
        }
    }
}
