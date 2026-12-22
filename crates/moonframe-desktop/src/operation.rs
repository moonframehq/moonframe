//! One retained snapshot per operation. Watchers never enqueue progress.
use {
    crate::{Error, identifiers, lock},
    serde::{Deserialize, Serialize},
    std::{
        fmt,
        sync::{
            Arc, Condvar, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
    },
    uuid::Uuid,
};

identifiers!(RequestId);
pub type Sequence = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct OperationId(Uuid);

impl OperationId {
    pub fn random() -> Self {
        Self(Uuid::new_v4())
    }
}

impl TryFrom<String> for OperationId {
    type Error = Error;

    fn try_from(value: String) -> Result<Self, Error> {
        let id = Uuid::parse_str(&value).map_err(|_| Error::Invalid)?;
        if id.to_string() != value {
            return Err(Error::Invalid);
        }
        Ok(Self(id))
    }
}

impl From<OperationId> for String {
    fn from(value: OperationId) -> Self {
        value.to_string()
    }
}

impl fmt::Display for OperationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Accepted,
    Running,
    Completed,
    Failed,
    Cancelled,
    Unknown,
}

impl State {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub op: OperationId,
    #[serde(with = "crate::decimal")]
    pub seq: Sequence,
    pub state: State,
    pub code: Option<Error>,
    /// Permille, when known.
    pub progress: Option<u16>,
}

impl Snapshot {
    /// The outcome of finished local work that never went through a registry.
    pub fn completed(op: OperationId) -> Self {
        Self {
            op,
            seq: 1,
            state: State::Completed,
            code: None,
            progress: None,
        }
    }

    fn transition(&mut self, next: State, code: Option<Error>) -> bool {
        if self.state.is_terminal()
            || self.state == next
            || (next == State::Running && self.state != State::Accepted)
            || (next == State::Completed && self.state == State::Accepted)
        {
            return false;
        }
        self.seq += 1;
        self.state = next;
        self.code = code;
        true
    }
}

// The snapshot and both wakeup predicates share the condvar's mutex.
// Unknown is reconcilable until the last reporter goes away.
struct Latest {
    snapshot: Snapshot,
    reporting: bool,
    detached: bool,
}

pub(crate) struct Operation {
    id: OperationId,
    latest: Mutex<Latest>,
    changed: Condvar,
    cancel: AtomicBool,
}

impl Operation {
    pub(crate) fn new() -> Arc<Self> {
        let id = OperationId(Uuid::new_v4());
        Arc::new(Self {
            id,
            latest: Mutex::new(Latest {
                reporting: true,
                detached: false,
                snapshot: Snapshot {
                    op: id,
                    seq: 1,
                    state: State::Accepted,
                    code: None,
                    progress: None,
                },
            }),
            changed: Condvar::new(),
            cancel: AtomicBool::new(false),
        })
    }

    pub(crate) fn detach(&self) {
        lock(&self.latest).detached = true;
        self.changed.notify_all();
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        lock(&self.latest).snapshot.clone()
    }

    pub(crate) fn cancel(&self) -> Snapshot {
        let snapshot = &lock(&self.latest).snapshot;
        if !snapshot.state.is_terminal() {
            self.cancel.store(true, Ordering::Release);
        }
        snapshot.clone()
    }

    pub(crate) fn lost(&self) -> bool {
        self.transition(State::Unknown, None)
    }

    fn transition(&self, next: State, code: Option<Error>) -> bool {
        if lock(&self.latest).snapshot.transition(next, code) {
            self.changed.notify_all();
            return true;
        }
        false
    }

    pub(crate) fn read_guard(self: &Arc<Self>) -> ReadGuard {
        ReadGuard(self.clone())
    }
}

/// A reader can check delivery and identify its operation. It has no
/// ownership of the reporting channel and cannot keep it open.
pub(crate) struct ReadGuard(Arc<Operation>);

impl ReadGuard {
    pub(crate) fn id(&self) -> OperationId {
        self.0.id
    }

    pub(crate) fn stopped(&self) -> bool {
        self.0.cancel.load(Ordering::Acquire)
            || !matches!(
                lock(&self.0.latest).snapshot.state,
                State::Accepted | State::Running
            )
    }
}

/// Only the owner can publish outcomes. Losing the last reporter before
/// confirmation leaves an observable unknown outcome instead of a silent retry.
#[derive(Clone)]
pub struct Reporter(Arc<Owner>);

struct Owner(Arc<Operation>);

impl Drop for Owner {
    fn drop(&mut self) {
        let mut latest = lock(&self.0.latest);
        latest.reporting = false;
        latest.snapshot.transition(State::Unknown, None);
        // Even an already-unknown operation must wake blocked subscribers.
        self.0.changed.notify_all();
    }
}

impl Reporter {
    pub(crate) fn new(operation: Arc<Operation>) -> Self {
        Self(Arc::new(Owner(operation)))
    }

    fn operation(&self) -> &Operation {
        &self.0.0
    }

    pub fn id(&self) -> OperationId {
        self.operation().id
    }

    pub fn cancel_flag(&self) -> &AtomicBool {
        &self.operation().cancel
    }

    pub fn cancel_requested(&self) -> bool {
        self.cancel_flag().load(Ordering::Acquire)
    }

    pub fn progress(&self, permille: u16) -> bool {
        let current = &mut lock(&self.operation().latest).snapshot;
        if current.state != State::Running || permille > 1000 || current.progress == Some(permille)
        {
            return false;
        }
        current.progress = Some(permille);
        current.seq += 1;
        self.operation().changed.notify_all();
        true
    }

    pub fn running(&self) -> bool {
        self.operation().transition(State::Running, None)
    }

    pub fn complete(&self) -> bool {
        self.operation().transition(State::Completed, None)
    }

    pub fn cancelled(&self) -> bool {
        self.operation().transition(State::Cancelled, None)
    }

    pub fn fail(&self, code: Error) -> bool {
        self.operation().transition(State::Failed, Some(code))
    }

    pub fn unknown(&self) -> bool {
        self.operation().lost()
    }
}

/// A handle that wakes a blocked [`Subscription::recv`] without affecting the
/// operation or other subscribers.
#[derive(Clone)]
pub struct WatchCanceller {
    operation: Arc<Operation>,
    cancelled: Arc<AtomicBool>,
}

impl WatchCanceller {
    /// Stops this subscription and wakes any thread blocked in `recv`.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let _latest = lock(&self.operation.latest);
        self.operation.changed.notify_all();
    }
}

/// Blocking reads belong on workers. A slow consumer can observe sequence gaps.
pub struct Subscription {
    operation: Arc<Operation>,
    after: Sequence,
    // Most subscriptions never need an external wake-up handle.
    cancelled: Option<Arc<AtomicBool>>,
}

impl Subscription {
    pub(crate) fn new(operation: Arc<Operation>, after: Sequence) -> Self {
        Self {
            operation,
            after,
            cancelled: None,
        }
    }

    /// Returns a handle that cancels this subscription from another thread.
    pub fn canceller(&mut self) -> WatchCanceller {
        WatchCanceller {
            operation: self.operation.clone(),
            cancelled: self.cancelled.get_or_insert_with(Default::default).clone(),
        }
    }

    pub fn try_recv(&mut self) -> Result<Option<Snapshot>, Error> {
        self.next_snapshot(false)
    }

    pub fn recv(&mut self) -> Result<Snapshot, Error> {
        self.next_snapshot(true)?.ok_or(Error::Unavailable)
    }

    fn next_snapshot(&mut self, wait: bool) -> Result<Option<Snapshot>, Error> {
        let mut latest = lock(&self.operation.latest);
        loop {
            if latest.detached
                || self
                    .cancelled
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::Acquire))
            {
                return Err(Error::Unavailable);
            }
            if latest.snapshot.seq > self.after {
                self.after = latest.snapshot.seq;
                return Ok(Some(latest.snapshot.clone()));
            }
            if !latest.reporting || latest.snapshot.state.is_terminal() {
                return Err(Error::Unavailable);
            }
            if !wait {
                return Ok(None);
            }
            latest = self
                .operation
                .changed
                .wait(latest)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}
