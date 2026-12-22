//! The coordinator alone publishes state. A slow disk, a preview and a large
//! copy cannot block each other. Browsing is latest-wins; writes are FIFO.
use {
    crate::{
        Provider,
        dir::{Entry, discover::scan_with_packages},
        locations::available_space_label,
        operations::{Finished, Task, Update},
        ops::{
            history::History,
            jobs::{Retry, execute},
        },
        preview::read_preview,
    },
    moonframe_core::{Data, ListSource, SharedList},
    moonframe_providers::{Handle, Native, to_json},
    serde_json::Value,
    std::{
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, Sender, SyncSender},
        },
        thread,
        time::{Duration, Instant},
    },
};

pub(super) enum Transfer {
    Copy(Vec<PathBuf>, PathBuf),
    Drop(Vec<PathBuf>, PathBuf),
    Duplicate(Vec<PathBuf>),
    PutBack(Vec<PathBuf>),
    Retry(Retry),
    MakeFolder(PathBuf, Option<String>),
    Move(Vec<PathBuf>, PathBuf, Option<u64>),
    Rename(PathBuf, String),
    Replay(bool),
    Trash(Vec<PathBuf>),
}

impl Transfer {
    // Resolve on the transfer worker. Compare a link's own volume with
    // the destination folder's volume, following a link to that folder.
    pub(crate) fn for_drop(paths: Vec<PathBuf>, dest: PathBuf) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            if let Ok(folder) = dest.metadata()
                && paths.iter().all(|path| {
                    path.symlink_metadata()
                        .is_ok_and(|item| item.dev() == folder.dev())
                })
            {
                return Self::Move(paths, dest, None);
            }
        }
        Self::Copy(paths, dest)
    }
}

// A provider snapshot can be published for each preview. Keep the last
// move cheap to share even when it covered thousands of selected paths.
#[derive(Debug)]
struct Completed {
    ticket: u64,
    sources: Vec<PathBuf>,
}

impl ListSource for Completed {
    fn revision(&self) -> u64 {
        self.ticket
    }

    fn len(&self) -> usize {
        self.sources.len()
    }

    fn get(&self, index: usize) -> Option<Data> {
        Some(
            self.sources
                .get(index)?
                .to_string_lossy()
                .into_owned()
                .into(),
        )
    }
}

pub(crate) fn move_receipt(ticket: u64, moved: Vec<(PathBuf, PathBuf)>) -> Data {
    let completed = Completed {
        ticket,
        sources: moved.into_iter().map(|(src, _)| src).collect(),
    };
    Data::map([
        ("ticket", (ticket as i64).into()),
        (
            "completed",
            Data::VirtualList(SharedList::new(Arc::new(completed))),
        ),
    ])
}

pub(super) enum Event {
    Message(String, Value),
    Changed,
    Thumbnails,
    Listing(u64, PathBuf, Result<Vec<Entry>, String>, String),
    /// Provisional rows of a large folder still being read.
    Partial(u64, PathBuf, Vec<Entry>),
    Scanned(u64),
    Preview(u64, Value, Option<PathBuf>),
    Progress(Update),
    Transferred(Box<Finished>),
    Stop,
}

struct PreviewRequest {
    id: u64,
    path: Option<PathBuf>,
    step: Option<Instant>,
}

// A single step starts immediately. During rapid navigation only wait on
// the preview worker, and wake early on replacement, dismissal or shutdown.
const SETTLE: Duration = Duration::from_millis(80);

fn next_preview(
    rx: &mpsc::Receiver<PreviewRequest>,
    last: &mut Option<Instant>,
) -> Option<PreviewRequest> {
    let mut job = rx.recv().ok()?;
    loop {
        let rapid = job
            .step
            .zip(*last)
            .is_some_and(|(now, prev)| now.saturating_duration_since(prev) < SETTLE);
        *last = job.step;
        let wait = if rapid {
            job.step
                .map_or(Duration::ZERO, |t| SETTLE.saturating_sub(t.elapsed()))
        } else {
            Duration::ZERO
        };
        match rx.recv_timeout(wait) {
            Ok(newer) => job = newer,
            Err(mpsc::RecvTimeoutError::Timeout) => return Some(job),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn preview_data(path: &std::path::Path, native: bool) -> (Value, Option<PathBuf>) {
    let (mut item, image) = read_preview(path);
    if native
        && path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "pdf"
                        | "heic"
                        | "heif"
                        | "avif"
                        | "tif"
                        | "tiff"
                        | "dng"
                        | "raw"
                        | "cr2"
                        | "cr3"
                        | "nef"
                        | "arw"
                        | "raf"
                        | "orf"
                        | "rw2"
                        | "mov"
                        | "mp4"
                        | "m4v"
                        | "avi"
                        | "mp3"
                        | "wav"
                        | "m4a"
                        | "doc"
                        | "docx"
                        | "ppt"
                        | "pptx"
                        | "xls"
                        | "xlsx"
                        | "pages"
                        | "key"
                        | "numbers"
                        | "rtf"
                        | "psd"
                        | "svg"
                )
            })
    {
        item["native"] = true.into();
    }
    (item, image)
}

pub(super) struct Workers {
    generation: Arc<AtomicU64>,
    scans: Sender<(u64, Vec<PathBuf>)>,
    previews: Sender<PreviewRequest>,
    transfers: SyncSender<Task>,
}

impl Workers {
    #[cfg(test)]
    pub fn new(events: &Sender<Event>) -> Self {
        Self::start(events, None)
    }

    pub fn start(events: &Sender<Event>, services: Option<crate::FileServices>) -> Self {
        let generation = Arc::new(AtomicU64::new(0));
        let current = generation.clone();
        let (scans, rx) = mpsc::channel::<(u64, Vec<PathBuf>)>();
        let tx = events.clone();
        thread::spawn(move || {
            while let Ok(job) = rx.recv() {
                let (id, paths) = rx.try_iter().last().unwrap_or(job);
                let stale = || current.load(Ordering::Relaxed) != id;
                for (i, path) in paths.into_iter().enumerate() {
                    if stale() {
                        break;
                    }
                    let started = Instant::now();
                    let result =
                        scan_with_packages(&path, services.map(|s| s.package), stale, |rows, _| {
                            if !stale() {
                                let _ = tx.send(Event::Partial(id, path.clone(), rows));
                            }
                        })
                        .map(|(rows, stats)| {
                            if std::env::var_os("MOONFRAME_FS_PROFILE").is_some() {
                                eprintln!(
                                    "fs-scan {} {} first_ms={:.2} total_ms={:.2}",
                                    path.display(),
                                    stats.entries,
                                    stats.first.as_secs_f64() * 1e3,
                                    started.elapsed().as_secs_f64() * 1e3,
                                );
                            }
                            rows
                        })
                        .map_err(|e| e.to_string());
                    if stale() {
                        break;
                    }
                    let free = if i == 0 {
                        available_space_label(&path)
                    } else {
                        String::new()
                    };
                    if tx.send(Event::Listing(id, path, result, free)).is_err() {
                        return;
                    }
                }
                if tx.send(Event::Scanned(id)).is_err() {
                    return;
                }
            }
        });
        let (previews, rx) = mpsc::channel();
        let tx = events.clone();
        thread::spawn(move || {
            let mut last = None;
            while let Some(job) = next_preview(&rx, &mut last) {
                if let Some(path) = job.path {
                    let (item, image) = preview_data(&path, services.is_some());
                    if tx.send(Event::Preview(job.id, item, image)).is_err() {
                        break;
                    }
                }
            }
        });
        let (transfers, rx) = mpsc::sync_channel::<Task>(32);
        let tx = events.clone();
        thread::spawn(move || {
            let mut history = History::default();
            for job in rx {
                if tx
                    .send(execute(job, &mut history, services, tx.clone()))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            generation,
            scans,
            previews,
            transfers,
        }
    }

    pub fn scan(&self, paths: Vec<PathBuf>) -> u64 {
        let id = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.scans.send((id, paths));
        id
    }

    pub fn preview(&self, id: u64, path: Option<PathBuf>, stepping: bool) {
        let step = (stepping && path.is_some()).then(Instant::now);
        let _ = self.previews.send(PreviewRequest { id, path, step });
    }

    pub fn enqueue(&self, job: Task) -> Result<(), String> {
        self.transfers
            .try_send(job)
            .map_err(|_| "File transfer queue unavailable or full".to_owned())
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Runtime {
    pub(super) sender: Option<Sender<Event>>,
    pub(super) images: Option<PathBuf>,
    pub(super) services: Option<crate::FileServices>,
    pub(super) moves: crate::ClipboardMoves,
    pub(super) board: Option<Box<dyn crate::FileClipboard>>,
    #[cfg(all(feature = "desktop", unix))]
    pub(super) folders: Option<crate::FolderCollections>,
}

impl Native for Runtime {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.sender = Some(tx.clone());
        let host = host.clone();
        let images = self.images.take();
        let board = self.board.take();
        let moves = self.moves.clone();
        let services = self.services;
        #[cfg(all(feature = "desktop", unix))]
        let folders = self.folders.take();
        thread::Builder::new()
            .name("fs-coordinator".into())
            .spawn(move || {
                let mut provider = Provider::default();
                provider.exchange.board = board;
                provider.exchange.moved = moves;
                provider.desktop.services = services;
                #[cfg(all(feature = "desktop", unix))]
                provider.folders.install(folders);
                if let Some(images) = images {
                    provider.viewport.configure(images, tx.clone());
                }
                provider.start(&host, &tx);
                loop {
                    let event = if let Some(wait) = provider.navigation.waiting() {
                        match rx.recv_timeout(wait) {
                            Ok(event) => event,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                provider.navigation.spring();
                                provider.publish(&host);
                                continue;
                            },
                            Err(_) => break,
                        }
                    } else if let Ok(event) = rx.recv() {
                        event
                    } else {
                        break;
                    };
                    if matches!(event, Event::Stop) {
                        break;
                    }
                    provider.handle(&host, event);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if let Some(tx) = &self.sender
            && tx
                .send(Event::Message(from.to_owned(), to_json(&message)))
                .is_err()
        {
            host.fail("filesystem coordinator stopped");
        }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(tx) = self.sender.take() {
            let _ = tx.send(Event::Stop);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        crate::workers::{PreviewRequest, next_preview},
        std::{sync::mpsc, time::Instant},
    };

    #[test]
    fn file_exchange_native_preview_only_for_supported_files_with_desktop_services()
    -> std::io::Result<()> {
        use crate::workers::preview_data;
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("folder.pdf");
        std::fs::create_dir(&folder)?;
        assert!(preview_data(&folder, true).0.get("native").is_none());
        for ext in ["PDF", "heic", "cr3", "mov", "docx", "xlsx", "pptx", "txt"] {
            let file = dir.path().join(format!("document.{ext}"));
            std::fs::write(&file, "body")?;
            assert_eq!(preview_data(&file, true).0["native"] == true, ext != "txt");
            assert!(preview_data(&file, false).0.get("native").is_none());
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn file_exchange_local_drop_moves_and_can_be_undone() -> std::io::Result<()> {
        use crate::{
            ops::history::History,
            workers::{Event, Transfer},
        };
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("file");
        let dest = dir.path().join("folder");
        std::fs::write(&file, "local")?;
        std::fs::create_dir(&dest)?;
        let mut history = History::default();
        let job = Transfer::Drop(vec![file.clone()], dest.clone());
        let (tx, _rx) = mpsc::channel();
        let event = crate::ops::jobs::execute(
            crate::operations::Task {
                transfer: job,
                id: 1,
                interactive: true,
                stop: Default::default(),
                trash: dir.path().join("Trash"),
            },
            &mut history,
            None,
            tx,
        );
        assert!(matches!(event,Event::Transferred(r) if r.result.is_ok()));
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(dest.join("file"))?, "local");
        history.replay(false).unwrap();
        assert_eq!(std::fs::read_to_string(file)?, "local");
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::MetadataExt as _;
            // devfs is a separate mount. Only inspect the chosen job.
            let other = std::path::PathBuf::from("/dev");
            assert_ne!(other.metadata()?.dev(), dest.metadata()?.dev());
            assert!(matches!(
                Transfer::for_drop(vec![other], dest),
                Transfer::Copy(..)
            ));
        }
        Ok(())
    }

    #[test]
    fn rapid_steps_yield_to_explicit_preview_and_dismissal() {
        let (tx, rx) = mpsc::channel();
        let mut last = None;
        let send = |id, step| {
            tx.send(PreviewRequest {
                id,
                path: Some("image".into()),
                step,
            })
            .unwrap()
        };
        let now = Instant::now();
        send(1, Some(now));
        assert_eq!(next_preview(&rx, &mut last).unwrap().id, 1);
        assert_eq!(last, Some(now));
        send(2, Some(now));
        send(3, Some(now));
        send(4, None);
        assert_eq!(next_preview(&rx, &mut last).unwrap().id, 4);
        assert!(last.is_none());
        send(5, Some(now));
        send(6, Some(now));
        tx.send(PreviewRequest {
            id: 7,
            path: None,
            step: None,
        })
        .unwrap();
        assert!(next_preview(&rx, &mut last).unwrap().path.is_none());
        drop(tx);
        assert!(next_preview(&rx, &mut last).is_none());
    }
}
