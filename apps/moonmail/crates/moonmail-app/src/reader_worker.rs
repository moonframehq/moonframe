//! Dedicated read-only message reader workers (`moonmail-reader` and
//! `moonmail-reader-prefetch`).
//!
//! Each thread owns its own pure read-only WAL [`Archive`]
//! (`SQLITE_OPEN_READ_ONLY`, `PRAGMA query_only = ON`) and [`FileBlobs`] handle
//! so foreground clicks never wait behind sidebar counts, background writes, or
//! neighbor prefetching.
//!
//! Rapid selection changes coalesce via latest-selection-wins and push-wake
//! `provider:mail` immediately on completion instead of waiting for `tick()`.

use {
    crate::{
        fonts::ReaderFont,
        page,
        reader_backend::{Native, NativePages, ReaderBackend, Renderer, WebKit},
        reader_cache::{CachedDocument, CachedMessage, ReaderCache, ReaderCacheKey},
        reader_calendar, reader_highlight,
        reader_message::{self, ReaderMessage},
        reader_resources::{self, ReaderLinks},
    },
    moonmail_core::{BlobStore, MailDetail, MailRepository, MessageId},
    moonmail_store::{Archive, FileBlobs},
    std::{
        collections::HashMap,
        path::{Path, PathBuf},
        sync::{
            Arc, Condvar, Mutex,
            atomic::{AtomicU64, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    },
};

pub(crate) struct ReaderRequest {
    pub generation: u64,
    pub epoch: u64,
    pub id: MessageId,
    pub renderer: Renderer,
    pub font: ReaderFont,
    pub reader_dir: Option<PathBuf>,
    pub write_files: bool,
    pub revision: u64,
    pub search_terms: Vec<String>,
}

pub(crate) struct PrefetchBatch {
    pub epoch: u64,
    pub ids: Vec<MessageId>,
    pub renderer: Renderer,
    pub font: ReaderFont,
    pub search_terms: Vec<String>,
}

pub(crate) enum PreparedDocument {
    Native(NativePages),
    Webkit {
        style: Arc<str>,
        plain_fragment: Arc<str>,
        rich_fragment: Option<Arc<str>>,
        plain_url: String,
        html_url: String,
    },
}

pub(crate) struct LoadedMessage {
    pub detail: MailDetail,
    pub links: ReaderLinks,
    pub original: Option<Arc<[u8]>>,
    pub inspection: Result<ReaderMessage, String>,
    pub document: PreparedDocument,
    pub revision: u64,
}

pub(crate) struct ReaderReply {
    pub generation: u64,
    pub result: Result<LoadedMessage, String>,
}

pub(crate) struct ReaderWorker {
    requests: mpsc::Sender<ReaderRequest>,
    prefetch: mpsc::Sender<PrefetchBatch>,
    latest: Arc<AtomicU64>,
    done: Arc<(Mutex<u64>, Condvar)>,
    pub replies: mpsc::Receiver<ReaderReply>,
}

impl ReaderWorker {
    pub fn start(
        root: PathBuf,
        cache: ReaderCache,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let (requests, inbox) = mpsc::channel();
        let (prefetch, prefetch_inbox) = mpsc::channel();
        let (outbox, replies) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let done = Arc::new((Mutex::new(0u64), Condvar::new()));
        let worker_latest = Arc::clone(&latest);
        let worker_done = Arc::clone(&done);
        let reader_root = root.clone();
        let reader_cache = cache.clone();
        std::thread::Builder::new()
            .name("moonmail-reader".into())
            .spawn(move || {
                run(
                    &reader_root,
                    &inbox,
                    &outbox,
                    &worker_latest,
                    &worker_done,
                    &reader_cache,
                    &wake,
                );
            })?;
        std::thread::Builder::new()
            .name("moonmail-reader-prefetch".into())
            .spawn(move || run_prefetch(&root, &prefetch_inbox, &cache))?;
        Ok(Self {
            requests,
            prefetch,
            latest,
            done,
            replies,
        })
    }

    pub fn request(&self, request: ReaderRequest) -> bool {
        self.latest.store(request.generation, Ordering::Release);
        self.requests.send(request).is_ok()
    }

    pub fn prefetch(&self, batch: PrefetchBatch) {
        if !batch.ids.is_empty() {
            let _ = self.prefetch.send(batch);
        }
    }

    pub fn wait_generation(&self, generation: u64, timeout: Duration) {
        let (lock, cvar) = &*self.done;
        let deadline = Instant::now() + timeout;
        let mut completed = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while *completed < generation {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next, wait) = cvar
                .wait_timeout(completed, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            completed = next;
            if wait.timed_out() {
                break;
            }
        }
    }

    pub fn cancel(&self, generation: u64) {
        self.latest.store(generation, Ordering::Release);
    }
}

fn run(
    root: &Path,
    inbox: &mpsc::Receiver<ReaderRequest>,
    outbox: &mpsc::Sender<ReaderReply>,
    latest: &AtomicU64,
    done: &(Mutex<u64>, Condvar),
    cache: &ReaderCache,
    wake: &Arc<dyn Fn() + Send + Sync>,
) {
    let archive = match Archive::open_read_only(root) {
        Ok(archive) => archive,
        Err(error) => {
            tracing::warn!(%error, "reader worker could not open read-only archive");
            return;
        },
    };
    let blobs = FileBlobs::new(root);

    while let Ok(first) = inbox.recv() {
        let Some(request) = std::iter::once(first).chain(inbox.try_iter()).last() else {
            continue;
        };
        let generation = request.generation;
        if latest.load(Ordering::Acquire) != generation {
            continue;
        }
        let start = Instant::now();
        let outcome = load_message(root, &archive, &blobs, &request, latest);
        crate::perf::record("worker.reader", start);
        if let Some(result) = outcome {
            if let Ok(loaded) = &result {
                let key = ReaderCacheKey::new(
                    request.id,
                    request.renderer,
                    &request.font,
                    request.search_terms.clone(),
                );
                let cached_doc = match &loaded.document {
                    PreparedDocument::Native(pages) => CachedDocument::Native(pages.clone()),
                    PreparedDocument::Webkit {
                        style,
                        plain_fragment,
                        rich_fragment,
                        ..
                    } => CachedDocument::Webkit {
                        style: Arc::clone(style),
                        plain: Arc::clone(plain_fragment),
                        rich: rich_fragment.clone(),
                    },
                };
                let bytes = CachedMessage::estimate_bytes(
                    &loaded.detail,
                    loaded.original.as_ref(),
                    &loaded.inspection,
                    &cached_doc,
                );
                cache.insert_if_epoch(
                    request.epoch,
                    key,
                    CachedMessage {
                        detail: loaded.detail.clone(),
                        links: loaded.links.clone(),
                        original: loaded.original.clone(),
                        inspection: loaded.inspection.clone(),
                        document: cached_doc,
                        bytes,
                    },
                );
            }
            if outbox.send(ReaderReply { generation, result }).is_err() {
                return;
            }
            let (lock, cvar) = done;
            let mut completed = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if generation > *completed {
                *completed = generation;
            }
            cvar.notify_all();
            wake();
        }
    }
}

fn run_prefetch(root: &Path, inbox: &mpsc::Receiver<PrefetchBatch>, cache: &ReaderCache) {
    let archive = match Archive::open_read_only(root) {
        Ok(archive) => archive,
        Err(error) => {
            tracing::warn!(%error, "reader prefetch worker could not open read-only archive");
            return;
        },
    };
    let blobs = FileBlobs::new(root);
    let dummy_latest = AtomicU64::new(0);

    let mut pending: Option<PrefetchBatch> = None;
    loop {
        let batch = match pending.take() {
            Some(batch) => batch,
            None => match inbox.recv() {
                Ok(first) => std::iter::once(first).chain(inbox.try_iter()).last(),
                Err(_) => return,
            }
            .unwrap_or(PrefetchBatch {
                epoch: 0,
                ids: Vec::new(),
                renderer: Renderer::Webkit,
                font: ReaderFont::default(),
                search_terms: Vec::new(),
            }),
        };
        if batch.ids.is_empty() || cache.epoch() != batch.epoch {
            continue;
        }
        let mut interrupted = false;
        for id in batch.ids {
            if let Some(newer) = inbox.try_iter().last() {
                pending = Some(newer);
                interrupted = true;
                break;
            }
            if cache.epoch() != batch.epoch {
                interrupted = true;
                break;
            }
            let key =
                ReaderCacheKey::new(id, batch.renderer, &batch.font, batch.search_terms.clone());
            if cache.contains(&key) {
                continue;
            }
            let request = ReaderRequest {
                generation: 0,
                epoch: batch.epoch,
                id,
                renderer: batch.renderer,
                font: batch.font.clone(),
                reader_dir: None,
                write_files: false,
                revision: 0,
                search_terms: batch.search_terms.clone(),
            };
            let start = Instant::now();
            if let Some(Ok(loaded)) = load_message(root, &archive, &blobs, &request, &dummy_latest)
            {
                crate::perf::reader("worker.prefetch", start);
                let cached_doc = match loaded.document {
                    PreparedDocument::Native(pages) => CachedDocument::Native(pages),
                    PreparedDocument::Webkit {
                        style,
                        plain_fragment,
                        rich_fragment,
                        ..
                    } => CachedDocument::Webkit {
                        style,
                        plain: plain_fragment,
                        rich: rich_fragment,
                    },
                };
                let bytes = CachedMessage::estimate_bytes(
                    &loaded.detail,
                    loaded.original.as_ref(),
                    &loaded.inspection,
                    &cached_doc,
                );
                cache.insert_if_epoch(
                    batch.epoch,
                    key,
                    CachedMessage {
                        detail: loaded.detail,
                        links: loaded.links,
                        original: loaded.original,
                        inspection: loaded.inspection,
                        document: cached_doc,
                        bytes,
                    },
                );
            }
        }
        let _ = interrupted;
    }
}

/// Load, inspect, and render one message off `provider:mail`. Returns `None`
/// when a newer click superseded `request.generation` mid-flight.
fn load_message(
    root: &Path,
    archive: &Archive,
    blobs: &FileBlobs,
    request: &ReaderRequest,
    latest: &AtomicU64,
) -> Option<Result<LoadedMessage, String>> {
    let stale = || latest.load(Ordering::Acquire) != request.generation;

    let detail_start = Instant::now();
    let detail = match archive.detail(request.id) {
        Ok(detail) => detail,
        Err(error) => return Some(Err(format!("{error:#}"))),
    };
    crate::perf::reader("reader.detail", detail_start);
    if stale() {
        return None;
    }

    let links = match reader_resources::links(&detail.text, detail.html.as_deref()) {
        Ok(links) => links,
        Err(error) => return Some(Err(format!("{error:#}"))),
    };
    if stale() {
        return None;
    }

    let outgoing = archive.in_outgoing_mailbox(request.id);
    let raw: Result<Arc<[u8]>, String> = blobs
        .get(&detail.blob)
        .map(Arc::from)
        .map_err(|error| format!("{error:#}"));
    if stale() {
        return None;
    }

    let original = raw.as_ref().ok().cloned();
    let cid = detail
        .html
        .as_deref()
        .is_some_and(|html| html.to_ascii_lowercase().contains("cid:"));
    let trusted_auth = archive
        .message_account(request.id)
        .ok()
        .map(|account| reader_message::trusted_auth_domains(root, &account))
        .unwrap_or_default();
    let inspection = match (&raw, outgoing) {
        (Ok(bytes), Ok(outgoing)) => reader_message::read(bytes, outgoing, cid, &trusted_auth)
            .map_err(|error| format!("{error:#}")),
        (Err(error), _) => Err(error.clone()),
        (_, Err(error)) => Err(format!("{error:#}")),
    };
    if stale() {
        return None;
    }

    let embedded: Arc<HashMap<String, String>> = inspection
        .as_ref()
        .map(|message| Arc::new(message.images.resources.clone()))
        .unwrap_or_default();
    let remote: Arc<HashMap<String, String>> = Arc::default();

    let rich = detail
        .html
        .as_deref()
        .map(|html| page::sanitize_images(html, embedded, remote));

    let empty_message = ReaderMessage::default();
    let message = inspection.as_ref().unwrap_or(&empty_message);
    let card = message
        .event
        .as_ref()
        .map(reader_calendar::card)
        .unwrap_or_default();
    let compose = |body: String, is_rich: bool| {
        let body = reader_highlight::highlight(&body, &request.search_terms);
        format!(
            "{card}{body}{}",
            reader_message::attached_fragment(&message.attached, is_rich)
        )
    };
    let plain_is_text =
        request.search_terms.is_empty() && card.is_empty() && message.attached.is_empty();
    let plain_fragment = compose(page::plain_fragment(&detail.text), false);
    let rich_fragment = rich.map(|html| compose(html, true));
    if stale() {
        return None;
    }

    let document = match build_document(
        request,
        &detail.text,
        &plain_fragment,
        rich_fragment.as_deref(),
        plain_is_text,
    ) {
        Ok(document) => document,
        Err(error) => return Some(Err(error)),
    };
    if stale() {
        return None;
    }

    Some(Ok(LoadedMessage {
        detail,
        links,
        original,
        inspection,
        document,
        revision: request.revision,
    }))
}

fn build_document(
    request: &ReaderRequest,
    raw_plain: &str,
    plain_fragment: &str,
    rich_fragment: Option<&str>,
    plain_is_text: bool,
) -> Result<PreparedDocument, String> {
    let font = &request.font;
    match request.renderer {
        Renderer::Native => {
            let plain = if plain_is_text {
                Native.plain(raw_plain, font)
            } else {
                Native.prepare(plain_fragment, font)
            }
            .map_err(|error| -> String { match error {} })?;
            let rich = rich_fragment
                .map(|fragment| Native.prepare(fragment, font))
                .transpose()
                .map_err(|error| -> String { match error {} })?
                .map(Into::into);
            Ok(PreparedDocument::Native(NativePages {
                revision: request.revision,
                plain: Some(plain.into()),
                rich,
            }))
        },
        Renderer::Webkit => {
            let style: Arc<str> = page::stylesheet(font).into();
            let plain_arc: Arc<str> = plain_fragment.into();
            let rich_arc: Option<Arc<str>> = rich_fragment.map(Into::into);
            let (plain_url, html_url) = if request.write_files {
                let Some(directory) = request.reader_dir.as_deref() else {
                    return Err("Reader directory is missing".into());
                };
                let web = |alternative| WebKit {
                    directory,
                    alternative,
                    revision: request.revision,
                };
                let plain_url = web("plain")
                    .prepare(plain_fragment, font)
                    .map_err(|error| error.to_string())?;
                let html_url = rich_fragment
                    .map(|fragment| web("message").prepare(fragment, font))
                    .transpose()
                    .map_err(|error| error.to_string())?
                    .unwrap_or_default();
                (plain_url, html_url)
            } else {
                (String::new(), String::new())
            };
            Ok(PreparedDocument::Webkit {
                style,
                plain_fragment: plain_arc,
                rich_fragment: rich_arc,
                plain_url,
                html_url,
            })
        },
    }
}
