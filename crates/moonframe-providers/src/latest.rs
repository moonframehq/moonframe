//! A single background job with one replaceable pending input. Useful for
//! live queries and indexes where only the latest complete answer matters.

use {
    moonframe_core::perf::{ProviderInput, ProviderRevision},
    std::{
        num::NonZeroU64,
        sync::{
            Arc, Condvar, Mutex, PoisonError, Weak,
            atomic::{AtomicU64, Ordering},
        },
        thread,
    },
};

#[derive(Debug)]
struct Clock {
    name: String,
    current: AtomicU64,
    accepted: AtomicU64,
}

struct Queue<T> {
    input: Mutex<Option<Pending<T>>>,
    ready: Condvar,
    clock: Arc<Clock>,
}

struct Pending<T> {
    value: T,
    ticket: crate::correlation::Ticket,
    waiting: bool,
    request: u64,
    dispatch: Option<NonZeroU64>,
}

/// Check between expensive operations, including before updating a local
/// cache. Dropping the worker cancels the current revision too.
#[derive(Clone, Debug)]
pub struct Revision {
    pub(crate) ticket: crate::correlation::Ticket,
    worker: thread::ThreadId,
    dispatch: Option<NonZeroU64>,
    stamp: ProviderRevision,
    clock: Arc<Clock>,
}

impl Revision {
    pub fn input(&self) -> ProviderInput {
        ProviderInput {
            worker: Some(self.worker),
            dispatch: self.dispatch,
            revision: self.stamp,
        }
    }

    /// The request this worker is answering and the generation it read.
    pub fn stamp(&self) -> ProviderRevision {
        self.stamp
    }

    /// The last value handed to the host can suppress identical refreshes.
    /// A result merely waiting in the mailbox cannot.
    pub fn accepted(&self) -> bool {
        self.clock.accepted.load(Ordering::Acquire) == self.stamp.generation
    }

    pub(crate) fn accept(&self) {
        self.clock
            .accepted
            .store(self.stamp.generation, Ordering::Release);
        self.mark("accepted");
    }

    pub(crate) fn mark(&self, stage: &'static str) {
        moonframe_core::perf::revision(stage, &self.clock.name, self.input());
    }

    pub fn cancelled(&self) -> bool {
        self.stamp.generation != self.clock.current.load(Ordering::Acquire)
    }
}

/// A callback (for example a file watcher) can invalidate the work without
/// keeping a provider alive.
pub struct Trigger<T>(Weak<Queue<T>>, thread::ThreadId);

impl<T> Trigger<T> {
    /// A new request. Both numbers start at one for the initial input.
    pub fn update(&self, change: impl FnOnce(&mut T)) {
        self.change(true, change);
    }

    /// Refresh the current request without attributing a new user action.
    pub fn invalidate(&self, change: impl FnOnce(&mut T)) {
        self.change(false, change);
    }

    fn change(&self, new_request: bool, change: impl FnOnce(&mut T)) {
        let Some(queue) = self.0.upgrade() else {
            return;
        };
        let mut input = queue.input.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(pending) = input.as_mut() else {
            return;
        };
        change(&mut pending.value);
        let (sequence, ticket) = crate::native::job_dispatch();
        if new_request {
            pending.request = pending.request.wrapping_add(1);
            pending.dispatch = sequence;
        }
        // Refreshes inherit the performance dispatch, never its causal
        // token. If changes merged before the worker read them, neither
        // request is a unique cause.
        pending.ticket = if new_request && !pending.waiting {
            ticket
        } else {
            None
        };
        pending.waiting = true;
        let request = pending.request;
        let dispatch = pending.dispatch;
        let generation = queue
            .clock
            .current
            .fetch_add(1, Ordering::Release)
            .wrapping_add(1);
        drop(input);
        queue.ready.notify_one();
        moonframe_core::perf::revision(
            if new_request {
                "requested"
            } else {
                "invalidated"
            },
            &queue.clock.name,
            ProviderInput {
                worker: Some(self.1),
                dispatch,
                revision: ProviderRevision {
                    request,
                    generation,
                },
            },
        );
    }
}

/// An opt-in companion to `publish = "latest"`. Merges requests *before*
/// processing as well as discarding superseded answers. Callbacks run on
/// one worker thread. They must return promptly on cancellation.
pub struct Latest<T>(Arc<Queue<T>>, thread::ThreadId);

impl<T: Clone + Send + 'static> Latest<T> {
    /// Starts immediately with `initial`. Keep input cheap to clone. The
    /// build closure may retain its own private index across requests.
    pub fn start<R: Send + 'static>(
        name: &str,
        initial: T,
        mut build: impl FnMut(T, &Revision, Trigger<T>) -> Option<R> + Send + 'static,
        mut deliver: impl FnMut(R, Revision) + Send + 'static,
    ) -> std::io::Result<Self> {
        let queue = Arc::new(Queue {
            input: Mutex::new(Some(Pending {
                value: initial,
                ticket: None,
                waiting: false,
                request: 1,
                dispatch: None,
            })),
            ready: Condvar::new(),
            clock: Arc::new(Clock {
                name: name.to_owned(),
                current: AtomicU64::new(1),
                accepted: AtomicU64::new(0),
            }),
        });
        let shared = queue.clone();
        let worker = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let mut revision = Revision {
                    ticket: None,
                    worker: thread::current().id(),
                    dispatch: None,
                    stamp: ProviderRevision {
                        request: 0,
                        generation: 0,
                    },
                    clock: shared.clock.clone(),
                };
                loop {
                    let request = {
                        let input = shared.input.lock().unwrap_or_else(PoisonError::into_inner);
                        let mut input = shared
                            .ready
                            .wait_while(input, |item| item.is_some() && !revision.cancelled())
                            .unwrap_or_else(PoisonError::into_inner);
                        let Some(pending) = input.as_mut() else {
                            return;
                        };
                        pending.waiting = false;
                        revision.ticket = pending.ticket.take();
                        revision.dispatch = pending.dispatch;
                        revision.stamp = ProviderRevision {
                            request: pending.request,
                            generation: shared.clock.current.load(Ordering::Acquire),
                        };
                        pending.value.clone()
                    };
                    revision.mark("started");
                    let answer = build(
                        request,
                        &revision,
                        Trigger(Arc::downgrade(&shared), revision.worker),
                    );
                    if revision.cancelled() {
                        revision.mark("cancelled");
                    } else if let Some(answer) = answer {
                        revision.mark("ready");
                        deliver(answer, revision.clone());
                    } else {
                        revision.mark("skipped");
                    }
                }
            })?;
        Ok(Self(queue, worker.thread().id()))
    }

    pub fn trigger(&self) -> Trigger<T> {
        Trigger(Arc::downgrade(&self.0), self.1)
    }
}

impl<T> Drop for Latest<T> {
    fn drop(&mut self) {
        let mut input = self.0.input.lock().unwrap_or_else(PoisonError::into_inner);
        *input = None;
        self.0.clock.current.fetch_add(1, Ordering::Release);
        self.0.ready.notify_one();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::latest::Latest,
        std::{sync::mpsc, time::Duration},
    };

    #[test]
    fn refreshes_retain_the_request_that_started_the_work() {
        let (send, results) = mpsc::channel();
        let job = Latest::start(
            "search",
            (),
            |_, _, _| Some(()),
            move |(), rev| send.send(rev.stamp()).unwrap(),
        )
        .unwrap();
        let receive = || {
            let stamp = results.recv_timeout(Duration::from_secs(3)).unwrap();
            (stamp.request, stamp.generation)
        };
        assert_eq!(receive(), (1, 1));
        job.trigger().invalidate(|_| {});
        assert_eq!(receive(), (1, 2));
        job.trigger().update(|_| {});
        assert_eq!(receive(), (2, 3));
        job.trigger().invalidate(|_| {});
        assert_eq!(receive(), (2, 4));
    }

    #[test]
    fn replaces_pending_work_and_discards_an_obsolete_result() {
        let (start, started) = mpsc::channel();
        let (go, paused) = mpsc::channel();
        let (send, results) = mpsc::channel();
        let wait = Duration::from_secs(3);
        let job = Latest::start(
            "test",
            1,
            move |n, rev, _| {
                if n == 1 {
                    start.send(()).unwrap();
                    paused.recv_timeout(wait).unwrap();
                    assert!(rev.cancelled());
                }
                Some(n)
            },
            move |n, revision| send.send((n, revision.stamp().request)).unwrap(),
        )
        .unwrap();
        started.recv_timeout(wait).unwrap();
        let trigger = job.trigger();
        for n in 2..=100 {
            trigger.update(|value| *value = n);
        }
        go.send(()).unwrap();
        assert_eq!(results.recv_timeout(wait).unwrap(), (100, 100));
        drop(job);
        trigger.update(|_| panic!("worker was dropped"));
        assert!(matches!(
            results.recv_timeout(wait),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }
}
