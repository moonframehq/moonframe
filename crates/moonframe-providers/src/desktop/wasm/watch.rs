//! Bounded watcher bridge delivering host-only `desktop_event` notifications
//! to a loaded provider instance's worker queue with epoch and unwatch checks.

use {
    super::protocol::desktop_event_data,
    crate::{
        Message,
        capability::{DesktopEventTag, DispatchContext},
    },
    moonframe_desktop::{State, Subscription, WatchCanceller},
    std::{
        any::Any,
        sync::{
            Arc, Condvar, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    },
};

/// Maximum queued non-terminal `desktop_event` messages per subscription.
/// Terminal snapshots bypass this cap so completion/failure/cancel is never lost.
const MAX_QUEUED_EVENTS: usize = 16;

pub(super) struct WatchQueue {
    queued: Mutex<usize>,
    room: Condvar,
    closed: AtomicBool,
}

impl WatchQueue {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            queued: Mutex::new(0),
            room: Condvar::new(),
            closed: AtomicBool::new(false),
        })
    }

    fn close(&self) {
        self.closed.store(true, Ordering::Release);
        let _guard = self.queued.lock().unwrap_or_else(PoisonError::into_inner);
        self.room.notify_all();
    }

    fn acquire(self: &Arc<Self>, live: &dyn Fn() -> bool) -> Option<QueuePermit> {
        let mut count = self.queued.lock().unwrap_or_else(PoisonError::into_inner);
        while *count >= MAX_QUEUED_EVENTS {
            if self.closed.load(Ordering::Acquire) || !live() {
                return None;
            }
            count = self
                .room
                .wait(count)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if self.closed.load(Ordering::Acquire) || !live() {
            return None;
        }
        *count += 1;
        Some(QueuePermit(self.clone()))
    }
}

struct QueuePermit(Arc<WatchQueue>);

impl Drop for QueuePermit {
    fn drop(&mut self) {
        let mut count = self.0.queued.lock().unwrap_or_else(PoisonError::into_inner);
        *count = count.saturating_sub(1);
        self.0.room.notify_one();
    }
}

pub(super) struct ActiveWatch {
    canceller: WatchCanceller,
    active: Arc<AtomicBool>,
    queue: Arc<WatchQueue>,
}

impl ActiveWatch {
    pub(super) fn new(canceller: WatchCanceller) -> (Self, Arc<AtomicBool>, Arc<WatchQueue>) {
        let active = Arc::new(AtomicBool::new(true));
        let queue = WatchQueue::new();
        (
            Self {
                canceller,
                active: active.clone(),
                queue: queue.clone(),
            },
            active,
            queue,
        )
    }

    pub(super) fn stop(&self) {
        self.active.store(false, Ordering::Release);
        self.canceller.cancel();
        self.queue.close();
    }
}

impl Drop for ActiveWatch {
    fn drop(&mut self) {
        self.stop();
    }
}

// Removing the active watch invalidates queued events. Let the final
// message hold this guard until it has crossed the epoch check. Explicit
// unwatch and unload still invalidate the tag immediately.
struct FinishWatch<F: Fn()>(F);

impl<F: Fn()> Drop for FinishWatch<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

pub(super) struct WatchSpawn {
    pub(super) subscription_id: String,
    pub(super) op_alias: String,
    pub(super) subscription: Subscription,
    pub(super) dispatch: DispatchContext,
    pub(super) watch_active: Arc<AtomicBool>,
    pub(super) queue: Arc<WatchQueue>,
    pub(super) is_epoch_active: Arc<dyn Fn(u64) -> bool + Send + Sync>,
    pub(super) on_finish: Box<dyn Fn(u64, &str) + Send + Sync>,
}

pub(super) fn spawn(args: WatchSpawn) -> Result<(), String> {
    thread::Builder::new()
        .name("desktop-watch".into())
        .spawn(move || run(args))
        .map(|_| ())
        .map_err(|e| format!("cannot start desktop watch worker: {e}"))
}

fn run(args: WatchSpawn) {
    let WatchSpawn {
        subscription_id,
        op_alias,
        mut subscription,
        dispatch,
        watch_active,
        queue,
        is_epoch_active,
        on_finish,
    } = args;
    let epoch = dispatch.epoch;
    let inbox = dispatch.inbox.clone();
    let id = subscription_id.clone();
    let finish = Arc::new(FinishWatch(move || on_finish(epoch, &id)));
    let live = move || {
        watch_active.load(Ordering::Acquire) && dispatch.is_active() && is_epoch_active(epoch)
    };
    let check_for_tag: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(live);

    loop {
        if !check_for_tag() {
            break;
        }
        let Ok(snapshot) = subscription.recv() else {
            break;
        };
        if !check_for_tag() {
            break;
        }
        let terminal = snapshot.state.is_terminal();
        let permit: Option<Arc<dyn Any + Send + Sync>> =
            if terminal || snapshot.state == State::Unknown {
                // Terminal outcomes and abandoned `Unknown` outcomes bypass
                // progress backpressure and retain `finish` until the inbox
                // checks them so the final snapshot is never dropped.
                Some(finish.clone())
            } else {
                let Some(permit) = queue.acquire(&|| check_for_tag()) else {
                    break;
                };
                Some(Arc::new((permit, finish.clone())))
            };
        let data = desktop_event_data(&subscription_id, &op_alias, &snapshot);
        let tag = DesktopEventTag::new(epoch, check_for_tag.clone(), permit);
        if !check_for_tag() {
            break;
        }
        if inbox
            .send(Message {
                from: String::new(),
                data,
                origin: None,
                desktop_event: Some(tag),
            })
            .is_err()
        {
            break;
        }
        if terminal {
            break;
        }
    }
}
