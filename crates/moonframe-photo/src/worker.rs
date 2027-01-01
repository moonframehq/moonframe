//! One sleeping actor per open window. The shared provider only routes
//! messages. No decode, database lock or join happens on that thread.
use {
    super::{Handle, OWNER, Request, Session, jobs::Indexed, reply},
    serde_json::{Value, json},
    std::{
        collections::VecDeque,
        path::{Path, PathBuf},
        sync::{
            Arc, Condvar, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    },
};

#[derive(Default)]
struct Queue {
    pending: VecDeque<Request>,
    tick: bool,
    closed: bool,
    jobs: Vec<Arc<AtomicBool>>,
}

impl Queue {
    fn push(&mut self, request: Request) -> Result<(), String> {
        if matches!(request, Request::Select { .. })
            && matches!(self.pending.back(), Some(Request::Select { .. }))
        {
            self.pending.pop_back();
        }
        if self.pending.len() >= 32 {
            return Err("Film Lab is busy.".into());
        }
        self.pending.push_back(request);
        Ok(())
    }

    fn cancel(&mut self) {
        self.closed = true;
        for job in &self.jobs {
            job.store(true, Ordering::Release);
        }
    }
}

#[derive(Default)]
struct Mailbox {
    queue: Mutex<Queue>,
    ready: Condvar,
}
impl Mailbox {
    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn next(&self) -> Option<(bool, Option<Request>)> {
        let mut queue = self
            .ready
            .wait_while(self.lock(), |q| {
                !q.closed && !q.tick && q.pending.is_empty()
            })
            .unwrap_or_else(|e| e.into_inner());
        if queue.closed {
            return None;
        }
        Some((std::mem::take(&mut queue.tick), queue.pending.pop_front()))
    }

    fn superseded(&self) -> bool {
        let q = self.lock();
        q.closed || matches!(q.pending.front(), Some(Request::Select { .. }))
    }

    fn run(&self, window: u64, root: &Path, state: &Path, host: &Handle) {
        let send = |value| host.send_to_origin(Some(window).into(), OWNER, reply(value));
        let mut session = None;
        while let Some((tick, request)) = self.next() {
            if session.is_none() && request.is_some() {
                match Session::new(window, state) {
                    Ok(s) => session = Some(s),
                    Err(e) => {
                        send(Err(e));
                        continue;
                    },
                }
            }
            let Some(s) = session.as_mut() else {
                continue;
            };
            if tick {
                // Let cancellation consume a racing completion without
                // replacing the library or sending a second foreground reply.
                let stopping = matches!(request, Some(Request::StopImport | Request::Close));
                s.poll(root, host, stopping, send);
            }
            let Some(request) = request else {
                continue;
            };
            let generation = match request {
                Request::Select { generation, .. } => Some(generation),
                _ => None,
            };
            let result = s.request(request, root, state, host, || self.superseded());
            // Closing never waits for a decode or a provider callback. Hand
            // off stop flags before dispatching the corresponding reply.
            {
                let mut queue = self.lock();
                queue.jobs.clear();
                queue.jobs.extend([
                    s.exports.stop.clone(),
                    s.indexer.stop.clone(),
                    s.library.stop.clone(),
                ]);
                if queue.closed {
                    queue.cancel();
                    return;
                }
            }
            let Some(generation) = generation else {
                send(result);
                continue;
            };
            if self.superseded() {
                continue;
            }
            let mut answer = result.unwrap_or_else(|e| json!({"problem":e}));
            answer["generation"] = json!(generation);
            send(Ok(answer));
        }
    }
}

impl Session {
    fn poll(
        &mut self,
        root: &Path,
        host: &Handle,
        stopping: bool,
        send: impl Fn(Result<Value, String>),
    ) {
        if !stopping && let Some(indexed) = self.indexer.drain() {
            send(indexed.map(|outcome| {
                if let Indexed::Loaded(library) = outcome {
                    self.library = library;
                    self.project = None;
                    self.tiles.start(&mut self.library, root, host);
                }
                self.snapshot()
            }));
        }
        if let Some(job) = self.exports.drain() {
            send(Ok(job));
        }
        match self.tiles.drain(&mut self.library, &self.db) {
            Ok(true) => send(Ok(json!({"tiles":self.library.snapshot()}))),
            Err(e) => send(Ok(json!({"tile_problem":e}))),
            Ok(false) => {},
        }
    }
}

pub(super) struct Worker(Arc<Mailbox>);
impl Drop for Worker {
    fn drop(&mut self) {
        self.0.lock().cancel();
        self.0.ready.notify_one();
    }
}

impl Worker {
    pub fn start(window: u64, root: PathBuf, state: PathBuf, host: Handle) -> Result<Self, String> {
        let mailbox = Arc::<Mailbox>::default();
        let inbox = mailbox.clone();
        std::thread::Builder::new()
            .name("photo-window".into())
            .spawn(move || inbox.run(window, &root, &state, &host))
            .map_err(|_| "Could not start the Film Lab worker.")?;
        Ok(Self(mailbox))
    }

    pub fn push(&self, request: Request) -> Result<(), String> {
        self.0.lock().push(request)?;
        self.0.ready.notify_one();
        Ok(())
    }

    pub fn tick(&self) {
        self.0.lock().tick = true;
        self.0.ready.notify_one();
    }
}

#[test]
fn navigation_is_bounded_and_close_cancels_jobs() {
    let mut q = Queue::default();
    for index in 1..=500 {
        assert!(
            q.push(Request::Select {
                index,
                generation: index as u64
            })
            .is_ok()
        );
    }
    assert_eq!(q.pending.len(), 1);
    assert!(matches!(
        q.pending.front(),
        Some(Request::Select { index: 500, .. })
    ));
    let stop = Arc::<AtomicBool>::default();
    q.jobs.push(stop.clone());
    q.cancel();
    assert!(stop.load(Ordering::Acquire));
}
