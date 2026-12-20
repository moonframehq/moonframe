//! Off-UI-thread layout worker owning parsed `litehtml` documents.
//!
//! All HTML/CSS parsing, text measurement, in-memory image decoding, and
//! display-list recording run on a dedicated worker thread so the UI thread
//! stays free for 120 Hz rendering. Width-only resizes reuse the parsed
//! document without re-parsing unless media queries or viewport units change.

use {
    crate::{
        engine::LiteDocument,
        measure::TextMeasurer,
        types::{DisplayList, RenderError, RenderInput},
    },
    std::{
        collections::HashMap,
        sync::{
            Arc, Condvar, Mutex,
            atomic::{AtomicU64, Ordering},
            mpsc,
        },
        thread::JoinHandle,
    },
};

/// Result emitted by [`LayoutWorker`] when a layout job finishes.
#[derive(Clone, Debug)]
pub struct LayoutResult {
    pub slot_id: u64,
    pub revision: u64,
    pub display_list: Arc<DisplayList>,
}

/// Optional wake callback invoked on the worker thread whenever a result is ready.
pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;

enum WorkerMessage {
    Layout {
        slot_id: u64,
        revision: u64,
        doc_key: u64,
        input: RenderInput,
        reply: Option<mpsc::Sender<Result<LayoutResult, RenderError>>>,
    },
    EvictSlot {
        slot_id: u64,
    },
    Shutdown,
}

struct CachedDoc {
    doc_key: u64,
    doc: LiteDocument,
}

/// Dedicated background thread that parses and lays out HTML emails into [`DisplayList`]s.
pub struct LayoutWorker {
    sender: mpsc::Sender<WorkerMessage>,
    latest_by_slot: Arc<Mutex<HashMap<u64, Arc<AtomicU64>>>>,
    results: Arc<Mutex<HashMap<u64, LayoutResult>>>,
    ready: Arc<(Mutex<u64>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl LayoutWorker {
    /// Start a dedicated `moonmail-layout` worker thread.
    pub fn start(
        measurer: Arc<dyn TextMeasurer>,
        wake: Option<WakeCallback>,
    ) -> Result<Self, RenderError> {
        let (sender, receiver) = mpsc::channel::<WorkerMessage>();
        let latest_by_slot: Arc<Mutex<HashMap<u64, Arc<AtomicU64>>>> = Default::default();
        let results: Arc<Mutex<HashMap<u64, LayoutResult>>> = Default::default();
        let ready = Arc::new((Mutex::new(0u64), Condvar::new()));

        let worker_latest = Arc::clone(&latest_by_slot);
        let worker_results = Arc::clone(&results);
        let worker_ready = Arc::clone(&ready);

        let thread = std::thread::Builder::new()
            .name("moonmail-layout".into())
            .spawn(move || {
                run_worker(
                    receiver,
                    measurer,
                    wake,
                    worker_latest,
                    worker_results,
                    worker_ready,
                );
            })?;

        Ok(Self {
            sender,
            latest_by_slot,
            results,
            ready,
            thread: Some(thread),
        })
    }

    /// Queue an asynchronous layout job for `slot_id`. Rapid resizes or message
    /// switches coalesce via latest-revision-wins per slot.
    pub fn submit(&self, slot_id: u64, revision: u64, doc_key: u64, input: RenderInput) -> bool {
        let counter = self.slot_counter(slot_id);
        counter.store(revision, Ordering::Release);
        self.sender
            .send(WorkerMessage::Layout {
                slot_id,
                revision,
                doc_key,
                input,
                reply: None,
            })
            .is_ok()
    }

    /// Submit a job and wait synchronously for its [`LayoutResult`] (useful in tests
    /// and headless snapshot pipelines).
    pub fn render_blocking(
        &self,
        slot_id: u64,
        revision: u64,
        doc_key: u64,
        input: RenderInput,
    ) -> Result<LayoutResult, RenderError> {
        let counter = self.slot_counter(slot_id);
        counter.store(revision, Ordering::Release);
        let (tx, rx) = mpsc::channel();
        self.sender
            .send(WorkerMessage::Layout {
                slot_id,
                revision,
                doc_key,
                input,
                reply: Some(tx),
            })
            .map_err(|_| RenderError::WorkerStopped)?;
        rx.recv().map_err(|_| RenderError::WorkerStopped)?
    }

    /// Read the most recently finished [`LayoutResult`] for `slot_id` without blocking.
    pub fn latest(&self, slot_id: u64) -> Option<LayoutResult> {
        self.results
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&slot_id)
            .cloned()
    }

    /// Release the cached parsed document for `slot_id` on the worker thread.
    pub fn evict_slot(&self, slot_id: u64) {
        self.results
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&slot_id);
        let _ = self.sender.send(WorkerMessage::EvictSlot { slot_id });
    }

    /// Wait until at least one job completes after `after_seq`, or until `timeout` expires.
    pub fn wait_next(&self, after_seq: u64, timeout: std::time::Duration) -> u64 {
        let (lock, cvar) = &*self.ready;
        let guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *guard > after_seq {
            return *guard;
        }
        let (guard, _) = cvar
            .wait_timeout(guard, timeout)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard
    }

    fn slot_counter(&self, slot_id: u64) -> Arc<AtomicU64> {
        let mut map = self
            .latest_by_slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(
            map.entry(slot_id)
                .or_insert_with(|| Arc::new(AtomicU64::new(0))),
        )
    }
}

impl Drop for LayoutWorker {
    fn drop(&mut self) {
        let _ = self.sender.send(WorkerMessage::Shutdown);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn run_worker(
    receiver: mpsc::Receiver<WorkerMessage>,
    measurer: Arc<dyn TextMeasurer>,
    wake: Option<WakeCallback>,
    latest_by_slot: Arc<Mutex<HashMap<u64, Arc<AtomicU64>>>>,
    results: Arc<Mutex<HashMap<u64, LayoutResult>>>,
    ready: Arc<(Mutex<u64>, Condvar)>,
) {
    let mut cache: HashMap<u64, CachedDoc> = HashMap::new();

    while let Ok(first) = receiver.recv() {
        // Drain queued messages so rapid resize bursts coalesce to the newest job per slot.
        let mut pending = vec![first];
        while let Ok(next) = receiver.try_recv() {
            pending.push(next);
        }

        // Keep only the last layout request per slot while preserving explicit evictions/shutdown.
        let mut shutdown = false;
        let mut latest_jobs: HashMap<
            u64,
            (
                u64,
                u64,
                RenderInput,
                Option<mpsc::Sender<Result<LayoutResult, RenderError>>>,
            ),
        > = HashMap::new();
        for msg in pending {
            match msg {
                WorkerMessage::Shutdown => {
                    shutdown = true;
                },
                WorkerMessage::EvictSlot { slot_id } => {
                    cache.remove(&slot_id);
                    latest_jobs.remove(&slot_id);
                },
                WorkerMessage::Layout {
                    slot_id,
                    revision,
                    doc_key,
                    input,
                    reply,
                } => {
                    if let Some((_, _, _, Some(prev_reply))) =
                        latest_jobs.insert(slot_id, (revision, doc_key, input, reply))
                    {
                        let _ = prev_reply.send(Err(RenderError::WorkerStopped));
                    }
                },
            }
        }

        for (slot_id, (revision, doc_key, input, reply)) in latest_jobs {
            if is_stale(&latest_by_slot, slot_id, revision) && reply.is_none() {
                continue;
            }
            let outcome = process_job(&mut cache, &measurer, slot_id, revision, doc_key, &input);
            match outcome {
                Ok(result) => {
                    if !is_stale(&latest_by_slot, slot_id, revision) || reply.is_some() {
                        results
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .insert(slot_id, result.clone());
                        let (lock, cvar) = &*ready;
                        let mut seq = lock
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        *seq = seq.saturating_add(1);
                        cvar.notify_all();
                        drop(seq);
                        if let Some(wake) = &wake {
                            wake();
                        }
                    }
                    if let Some(tx) = reply {
                        let _ = tx.send(Ok(result));
                    }
                },
                Err(error) => {
                    if let Some(tx) = reply {
                        let _ = tx.send(Err(error));
                    }
                },
            }
        }

        if shutdown {
            break;
        }
    }
}

fn is_stale(
    latest_by_slot: &Mutex<HashMap<u64, Arc<AtomicU64>>>,
    slot_id: u64,
    revision: u64,
) -> bool {
    let map = latest_by_slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.get(&slot_id)
        .is_some_and(|counter| counter.load(Ordering::Acquire) > revision)
}

fn process_job(
    cache: &mut HashMap<u64, CachedDoc>,
    measurer: &Arc<dyn TextMeasurer>,
    slot_id: u64,
    revision: u64,
    doc_key: u64,
    input: &RenderInput,
) -> Result<LayoutResult, RenderError> {
    let can_reuse = cache.get_mut(&slot_id).is_some_and(|cached| {
        cached.doc_key == doc_key
            && !cached.doc.needs_reparse_for_viewport(
                input.viewport_width,
                input.viewport_height,
                input.dark_mode,
            )
    });

    let display_list = if can_reuse {
        if let Some(cached) = cache.get_mut(&slot_id) {
            cached.doc.render_at(
                input.viewport_width,
                input.viewport_height,
                input.dark_mode,
                true,
            )
        } else {
            return Err(RenderError::ParseFailed);
        }
    } else {
        let mut doc = LiteDocument::parse(input, Arc::clone(measurer))?;
        let dl = doc.render_at(
            input.viewport_width,
            input.viewport_height,
            input.dark_mode,
            false,
        );
        cache.insert(slot_id, CachedDoc { doc_key, doc });
        dl
    };

    Ok(LayoutResult {
        slot_id,
        revision,
        display_list: Arc::new(display_list),
    })
}
