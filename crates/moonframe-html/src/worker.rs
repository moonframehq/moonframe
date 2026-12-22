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
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
    },
};

/// The layout thread's stack. `gumbo` and `litehtml` recurse once per
/// level of the tree; [`crate::check_html_limits`] keeps a document to 256
/// levels, and should it ever miss a way to nest, the deepest tree the
/// element limit allows (16,383 levels) needs about 32 MiB. Address space
/// only: pages are committed as they are used.
const LAYOUT_STACK: usize = 64 << 20;

/// Result emitted by [`LayoutWorker`] when a layout job finishes.
#[derive(Clone, Debug)]
pub struct LayoutResult {
    pub slot_id: u64,
    pub revision: u64,
    pub doc_key: u64,
    pub display_list: Arc<DisplayList>,
}

/// Optional wake callback invoked on the worker thread whenever a result is ready.
pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;

enum WorkerMessage {
    Layout {
        slot_id: u64,
        generation: u64,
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

#[derive(Default)]
struct SlotState {
    generation: u64,
    latest_revision: u64,
}

#[derive(Default)]
struct WorkerShared {
    slots: HashMap<u64, SlotState>,
    results: HashMap<u64, LayoutResult>,
}

impl WorkerShared {
    fn begin_job(&mut self, slot_id: u64, revision: u64) -> u64 {
        let state = self.slots.entry(slot_id).or_default();
        state.latest_revision = revision;
        state.generation
    }

    fn evict(&mut self, slot_id: u64) {
        let state = self.slots.entry(slot_id).or_default();
        state.generation = state.generation.saturating_add(1);
        state.latest_revision = 0;
        self.results.remove(&slot_id);
    }

    fn is_current(&self, slot_id: u64, generation: u64, revision: u64) -> bool {
        self.slots.get(&slot_id).is_some_and(|state| {
            state.generation == generation && state.latest_revision == revision
        })
    }
}

struct CachedDoc {
    doc_key: u64,
    doc: LiteDocument,
}

/// Dedicated background thread that parses and lays out HTML documents into [`DisplayList`]s.
pub struct LayoutWorker {
    sender: mpsc::Sender<WorkerMessage>,
    shared: Arc<Mutex<WorkerShared>>,
    ready: Arc<(Mutex<u64>, Condvar)>,
    shutdown: Arc<AtomicBool>,
}

impl LayoutWorker {
    /// Start a dedicated `html-layout` worker thread.
    pub fn start(
        measurer: Arc<dyn TextMeasurer>,
        wake: Option<WakeCallback>,
    ) -> Result<Self, RenderError> {
        let (sender, receiver) = mpsc::channel::<WorkerMessage>();
        let shared: Arc<Mutex<WorkerShared>> = Default::default();
        let ready = Arc::new((Mutex::new(0u64), Condvar::new()));
        let shutdown = Arc::new(AtomicBool::new(false));

        let worker_shared = Arc::clone(&shared);
        let worker_ready = Arc::clone(&ready);
        let worker_shutdown = Arc::clone(&shutdown);

        std::thread::Builder::new()
            .name("html-layout".into())
            .stack_size(LAYOUT_STACK)
            .spawn(move || {
                run_worker(
                    receiver,
                    measurer,
                    wake,
                    worker_shared,
                    worker_ready,
                    worker_shutdown,
                );
            })?;

        Ok(Self {
            sender,
            shared,
            ready,
            shutdown,
        })
    }

    /// Queue an asynchronous layout job for `slot_id`. Rapid resizes or message
    /// switches coalesce via latest-revision-wins per slot.
    pub fn submit(&self, slot_id: u64, revision: u64, doc_key: u64, input: RenderInput) -> bool {
        let generation = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .begin_job(slot_id, revision);
        self.sender
            .send(WorkerMessage::Layout {
                slot_id,
                generation,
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
        let generation = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .begin_job(slot_id, revision);
        let (tx, rx) = mpsc::channel();
        self.sender
            .send(WorkerMessage::Layout {
                slot_id,
                generation,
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
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .results
            .get(&slot_id)
            .cloned()
    }

    /// Release the cached parsed document for `slot_id` and invalidate any
    /// in-flight jobs started before this eviction so they can never publish.
    pub fn evict_slot(&self, slot_id: u64) {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .evict(slot_id);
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
}

impl Drop for LayoutWorker {
    fn drop(&mut self) {
        // Never join on drop: ReaderView lives on the GPUI main thread and
        // closing a window must never block waiting for an in-flight layout.
        // Setting `shutdown` lets the worker skip queued jobs and exit on its own.
        self.shutdown.store(true, Ordering::Release);
        let _ = self.sender.send(WorkerMessage::Shutdown);
    }
}

type PendingJob = (
    u64,
    u64,
    u64,
    RenderInput,
    Option<mpsc::Sender<Result<LayoutResult, RenderError>>>,
);

fn run_worker(
    receiver: mpsc::Receiver<WorkerMessage>,
    measurer: Arc<dyn TextMeasurer>,
    wake: Option<WakeCallback>,
    shared: Arc<Mutex<WorkerShared>>,
    ready: Arc<(Mutex<u64>, Condvar)>,
    shutdown_flag: Arc<AtomicBool>,
) {
    let mut cache: HashMap<u64, CachedDoc> = HashMap::new();

    while let Ok(first) = receiver.recv() {
        // Drain queued messages so rapid resize bursts coalesce to the newest job per slot.
        let mut pending = vec![first];
        while let Ok(next) = receiver.try_recv() {
            pending.push(next);
        }

        // Keep only the last layout request per slot while preserving explicit evictions/shutdown.
        let mut shutdown = shutdown_flag.load(Ordering::Acquire);
        let mut latest_jobs: HashMap<u64, PendingJob> = HashMap::new();
        for msg in pending {
            match msg {
                WorkerMessage::Shutdown => {
                    shutdown = true;
                },
                WorkerMessage::EvictSlot { slot_id } => {
                    cache.remove(&slot_id);
                    if let Some((_, _, _, _, Some(prev_reply))) = latest_jobs.remove(&slot_id) {
                        let _ = prev_reply.send(Err(RenderError::WorkerStopped));
                    }
                },
                WorkerMessage::Layout {
                    slot_id,
                    generation,
                    revision,
                    doc_key,
                    input,
                    reply,
                } => {
                    if let Some((_, _, _, _, Some(prev_reply))) =
                        latest_jobs.insert(slot_id, (generation, revision, doc_key, input, reply))
                    {
                        let _ = prev_reply.send(Err(RenderError::WorkerStopped));
                    }
                },
            }
        }

        if shutdown {
            for (_, (_, _, _, _, reply)) in latest_jobs {
                if let Some(tx) = reply {
                    let _ = tx.send(Err(RenderError::WorkerStopped));
                }
            }
            break;
        }

        for (slot_id, (generation, revision, doc_key, input, reply)) in latest_jobs {
            if shutdown_flag.load(Ordering::Acquire) {
                if let Some(tx) = reply {
                    let _ = tx.send(Err(RenderError::WorkerStopped));
                }
                break;
            }
            let current = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_current(slot_id, generation, revision);
            if !current && reply.is_none() {
                continue;
            }

            let outcome = process_job(&mut cache, &measurer, slot_id, revision, doc_key, &input);
            // A document the renderer refuses shows as its plain text, so
            // the view never keeps the last document's page (and links).
            let shown = match &outcome {
                Ok(result) => result.clone(),
                Err(_) => {
                    refused_fallback(&mut cache, &measurer, slot_id, revision, doc_key, &input)
                },
            };
            let should_publish = {
                let mut guard = shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if !shutdown_flag.load(Ordering::Acquire)
                    && guard.is_current(slot_id, generation, revision)
                {
                    guard.results.insert(slot_id, shown);
                    true
                } else {
                    false
                }
            };
            if should_publish {
                let (lock, cvar) = &*ready;
                let mut seq = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *seq = seq.saturating_add(1);
                cvar.notify_all();
                drop(seq);
                if !shutdown_flag.load(Ordering::Acquire)
                    && let Some(wake) = &wake
                {
                    wake();
                }
            }
            if let Some(tx) = reply {
                let _ = tx.send(outcome);
            }
        }

        if shutdown_flag.load(Ordering::Acquire) {
            break;
        }
    }
}

/// The layout of `input`'s plain text, cached under the refused document's
/// key so a resize does not parse the refused one again; an empty page if
/// even that fails.
fn refused_fallback(
    cache: &mut HashMap<u64, CachedDoc>,
    measurer: &Arc<dyn TextMeasurer>,
    slot_id: u64,
    revision: u64,
    doc_key: u64,
    input: &RenderInput,
) -> LayoutResult {
    let plain = RenderInput {
        html: Arc::from(crate::limits::plain_text_document(&input.html)),
        ..input.clone()
    };
    process_job(cache, measurer, slot_id, revision, doc_key, &plain).unwrap_or_else(|_| {
        LayoutResult {
            slot_id,
            revision,
            doc_key,
            display_list: Arc::default(),
        }
    })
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
        doc_key,
        display_list: Arc::new(display_list),
    })
}
