//! Load look sources and decode pictures off the event-loop thread.

use {
    meridian_look::{
        Error, LookSources, MAX_IMAGE_BYTES, Pixmap, decode_image, decode_image_within,
        read_sources,
    },
    rustix::event::{EventfdFlags, eventfd},
    std::{
        collections::{HashSet, VecDeque},
        fs::{self, File},
        io::{self, Read, Write},
        os::fd::{AsFd, BorrowedFd},
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
            mpsc,
        },
        thread,
    },
};

const MAX_QUEUED_IMAGES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueState {
    /// Active on the worker or queued to decode.
    Pending,
    /// Queue is full; retry once slots open.
    Full,
    /// Already failed to decode for the current look generation.
    Failed,
}

type StagedResult = Result<Vec<(String, Arc<Pixmap>)>, Error>;

enum Work {
    LoadLook {
        id: u64,
        root: PathBuf,
        name: String,
    },
    NextLook {
        id: u64,
        root: PathBuf,
        current: String,
    },
    StageImages {
        id: u64,
        folder: PathBuf,
        srcs: Vec<String>,
        budget: usize,
    },
    Image {
        generation: u64,
        folder: PathBuf,
        src: String,
    },
}

enum RawDone {
    LookSources {
        id: u64,
        name: String,
        result: Result<LookSources, Error>,
    },
    StagedImages {
        id: u64,
        result: StagedResult,
    },
    Image {
        generation: u64,
        folder: PathBuf,
        src: String,
        result: Result<Arc<Pixmap>, Error>,
    },
}

pub enum Done {
    LookSources {
        id: u64,
        name: String,
        result: Result<LookSources, Error>,
    },
    StagedImages {
        id: u64,
        result: StagedResult,
    },
    Image {
        folder: PathBuf,
        src: String,
        result: Result<Arc<Pixmap>, Error>,
    },
}

/// Every folder with a `look.luau`, in a steady order. Runs on the worker thread.
fn list_looks(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let found = entry.path().join("look.luau").is_file();
            found.then(|| entry.file_name().to_str().map(str::to_owned))?
        })
        .collect();
    names.sort_unstable();
    names
}

fn decode_staged(
    id: u64,
    folder: &Path,
    srcs: Vec<String>,
    budget: usize,
    latest_look: &AtomicU64,
) -> Option<StagedResult> {
    let mut decoded = Vec::new();
    let mut total: usize = 0;
    for src in srcs {
        if latest_look.load(Ordering::Relaxed) != id {
            return None;
        }
        let remaining = budget.saturating_sub(total);
        match decode_image_within(folder, &src, remaining) {
            Ok(image) => {
                total = total.saturating_add(image.data().len());
                decoded.push((src, image));
            },
            Err(err) => return Some(Err(err)),
        }
    }
    if latest_look.load(Ordering::Relaxed) != id {
        return None;
    }
    Some(Ok(decoded))
}

pub struct Loader {
    tx: mpsc::Sender<Work>,
    rx: mpsc::Receiver<RawDone>,
    wake: File,
    look_job: u64,
    latest_look: Arc<AtomicU64>,
    image_gen: u64,
    latest_image: Arc<AtomicU64>,
    stage_budget: usize,
    max_queued_images: usize,
    /// At most one on-demand image decode is in flight on the worker at a time,
    /// bounding decoded pixels held in the channel to a single image.
    active_image: Option<(PathBuf, String)>,
    queued_images: VecDeque<(PathBuf, String)>,
    queued_set: HashSet<(PathBuf, String)>,
    failed: HashSet<(PathBuf, String)>,
}

impl Loader {
    pub fn new() -> io::Result<Self> {
        let wake = File::from(eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC)?);
        let mut worker_wake = wake.try_clone()?;
        let (tx, work_rx) = mpsc::channel::<Work>();
        let (done_tx, rx) = mpsc::channel::<RawDone>();
        let latest_look = Arc::new(AtomicU64::new(0));
        let latest_image = Arc::new(AtomicU64::new(0));
        let worker_look = Arc::clone(&latest_look);
        let worker_image = Arc::clone(&latest_image);
        thread::Builder::new()
            .name("meridian-loader".into())
            .spawn(move || {
                while let Ok(work) = work_rx.recv() {
                    let done = match work {
                        Work::LoadLook { id, root, name } => {
                            if worker_look.load(Ordering::Relaxed) != id {
                                continue;
                            }
                            let result = read_sources(&root.join(&name));
                            RawDone::LookSources { id, name, result }
                        },
                        Work::NextLook { id, root, current } => {
                            if worker_look.load(Ordering::Relaxed) != id {
                                continue;
                            }
                            let names = list_looks(&root);
                            let at = names.iter().position(|n| *n == current);
                            let Some(name) = names
                                .get(at.map_or(0, |i| (i + 1) % names.len().max(1)))
                                .cloned()
                            else {
                                continue;
                            };
                            let result = read_sources(&root.join(&name));
                            RawDone::LookSources { id, name, result }
                        },
                        Work::StageImages {
                            id,
                            folder,
                            srcs,
                            budget,
                        } => {
                            let Some(result) =
                                decode_staged(id, &folder, srcs, budget, &worker_look)
                            else {
                                continue;
                            };
                            RawDone::StagedImages { id, result }
                        },
                        Work::Image {
                            generation,
                            folder,
                            src,
                        } => {
                            if worker_image.load(Ordering::Relaxed) != generation {
                                continue;
                            }
                            let result = decode_image(&folder, &src);
                            RawDone::Image {
                                generation,
                                folder,
                                src,
                                result,
                            }
                        },
                    };
                    if done_tx.send(done).is_err() {
                        break;
                    }
                    let _ = worker_wake.write(&1u64.to_ne_bytes());
                }
            })?;
        Ok(Self {
            tx,
            rx,
            wake,
            look_job: 0,
            latest_look,
            image_gen: 0,
            latest_image,
            stage_budget: MAX_IMAGE_BYTES,
            max_queued_images: MAX_QUEUED_IMAGES,
            active_image: None,
            queued_images: VecDeque::new(),
            queued_set: HashSet::new(),
            failed: HashSet::new(),
        })
    }

    pub fn look_job(&self) -> u64 {
        self.look_job
    }

    pub fn load_look(&mut self, root: &Path, name: &str) -> u64 {
        self.look_job = self.look_job.wrapping_add(1);
        self.latest_look.store(self.look_job, Ordering::Relaxed);
        let _ = self.tx.send(Work::LoadLook {
            id: self.look_job,
            root: root.to_path_buf(),
            name: name.to_owned(),
        });
        self.look_job
    }

    pub fn next_look(&mut self, root: &Path, current: &str) -> u64 {
        self.look_job = self.look_job.wrapping_add(1);
        self.latest_look.store(self.look_job, Ordering::Relaxed);
        let _ = self.tx.send(Work::NextLook {
            id: self.look_job,
            root: root.to_path_buf(),
            current: current.to_owned(),
        });
        self.look_job
    }

    /// Decode every picture a candidate look references within one shared byte cap.
    pub fn stage_images(&mut self, id: u64, folder: &Path, srcs: Vec<String>) {
        let _ = self.tx.send(Work::StageImages {
            id,
            folder: folder.to_path_buf(),
            srcs,
            budget: self.stage_budget,
        });
    }

    pub fn bump_images(&mut self) {
        self.image_gen = self.image_gen.wrapping_add(1);
        self.latest_image.store(self.image_gen, Ordering::Relaxed);
        self.active_image = None;
        self.queued_images.clear();
        self.queued_set.clear();
        self.failed.clear();
    }

    pub fn has_image_capacity(&self) -> bool {
        self.active_image.is_none() || self.queued_images.len() < self.max_queued_images
    }

    /// Queue a picture decode if it is not already running, queued, or known broken.
    /// Completed entries clear `active_image` on drain so evicted pictures can reload.
    pub fn request_image(&mut self, folder: &Path, src: &str) -> QueueState {
        let key = (folder.to_path_buf(), src.to_owned());
        if self.failed.contains(&key) {
            return QueueState::Failed;
        }
        if self.active_image.as_ref() == Some(&key) || self.queued_set.contains(&key) {
            return QueueState::Pending;
        }
        if self.active_image.is_none() {
            self.active_image = Some(key.clone());
            let _ = self.tx.send(Work::Image {
                generation: self.image_gen,
                folder: key.0,
                src: key.1,
            });
            return QueueState::Pending;
        }
        if self.queued_images.len() < self.max_queued_images {
            self.queued_set.insert(key.clone());
            self.queued_images.push_back(key);
            return QueueState::Pending;
        }
        QueueState::Full
    }

    fn pump_image(&mut self) {
        if self.active_image.is_some() {
            return;
        }
        while let Some(key) = self.queued_images.pop_front() {
            self.queued_set.remove(&key);
            if self.failed.contains(&key) {
                continue;
            }
            self.active_image = Some(key.clone());
            let _ = self.tx.send(Work::Image {
                generation: self.image_gen,
                folder: key.0,
                src: key.1,
            });
            break;
        }
    }

    pub fn drain(&mut self) -> Vec<Done> {
        let mut buf = [0u8; 8];
        while self.wake.read(&mut buf).is_ok() {}
        let mut ready = Vec::new();
        while let Ok(done) = self.rx.try_recv() {
            match done {
                RawDone::LookSources { id, name, result } => {
                    if id == self.look_job {
                        ready.push(Done::LookSources { id, name, result });
                    }
                },
                RawDone::StagedImages { id, result } => {
                    if id == self.look_job {
                        ready.push(Done::StagedImages { id, result });
                    }
                },
                RawDone::Image {
                    generation,
                    folder,
                    src,
                    result,
                } => {
                    if generation == self.image_gen {
                        let key = (folder.clone(), src.clone());
                        if self.active_image.as_ref() == Some(&key) {
                            self.active_image = None;
                        }
                        if result.is_err() {
                            self.failed.insert(key);
                        }
                        ready.push(Done::Image {
                            folder,
                            src,
                            result,
                        });
                    }
                },
            }
        }
        self.pump_image();
        ready
    }
}

impl AsFd for Loader {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        rustix::event::{PollFd, PollFlags, Timespec, poll},
    };

    fn wait_done(loader: &mut Loader) -> Vec<Done> {
        let mut fds = [PollFd::new(&*loader, PollFlags::IN)];
        let timeout = Timespec {
            tv_sec: 2,
            tv_nsec: 0,
        };
        let _ = poll(&mut fds, Some(&timeout));
        loader.drain()
    }

    fn write_png(path: &Path, side: u32, rgba: [u8; 4]) -> Result<(), Box<dyn std::error::Error>> {
        let mut map = Pixmap::new(side, side).ok_or("empty pixmap")?;
        for pixel in map.data_mut().as_chunks_mut::<4>().0 {
            *pixel = rgba;
        }
        map.save_png(path)?;
        Ok(())
    }

    #[test]
    fn completed_image_can_be_requested_again_after_eviction()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("loader-evict-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        write_png(&dir.join("pic.png"), 4, [10, 20, 30, 255])?;

        let mut loader = Loader::new()?;
        // Duplicate while in flight should only produce one result; after drain it can reload.
        assert_eq!(loader.request_image(&dir, "pic.png"), QueueState::Pending);
        assert_eq!(loader.request_image(&dir, "pic.png"), QueueState::Pending);
        let first = wait_done(&mut loader);
        assert_eq!(first.len(), 1);
        assert!(matches!(&first[0], Done::Image { result: Ok(_), .. }));

        // Simulate cache eviction: requesting the same picture again must succeed.
        assert_eq!(loader.request_image(&dir, "pic.png"), QueueState::Pending);
        let second = wait_done(&mut loader);
        assert_eq!(second.len(), 1);
        assert!(matches!(&second[0], Done::Image { result: Ok(_), .. }));

        // A missing picture fails once and reports Failed until bump_images().
        assert_eq!(
            loader.request_image(&dir, "missing.png"),
            QueueState::Pending
        );
        let bad = wait_done(&mut loader);
        assert_eq!(bad.len(), 1);
        assert!(matches!(&bad[0], Done::Image { result: Err(_), .. }));
        assert_eq!(
            loader.request_image(&dir, "missing.png"),
            QueueState::Failed
        );
        assert!(loader.active_image.is_none());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn queue_overflow_reports_full_and_reopens_capacity_on_drain()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("loader-full-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        for name in ["a.png", "b.png", "c.png"] {
            write_png(&dir.join(name), 4, [10, 20, 30, 255])?;
        }
        let mut loader = Loader::new()?;
        loader.max_queued_images = 1;
        assert_eq!(loader.request_image(&dir, "a.png"), QueueState::Pending);
        assert_eq!(loader.request_image(&dir, "b.png"), QueueState::Pending);
        assert!(!loader.has_image_capacity());
        assert_eq!(loader.request_image(&dir, "c.png"), QueueState::Full);

        // Once the active decode completes and pumps the queued item, capacity reopens for c.png.
        let _ = wait_done(&mut loader);
        assert!(loader.has_image_capacity());
        assert_eq!(loader.request_image(&dir, "c.png"), QueueState::Pending);
        let mut decoded = 0;
        while loader.active_image.is_some() || !loader.queued_images.is_empty() {
            decoded += wait_done(&mut loader).len();
        }
        assert!(decoded >= 2);

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn staged_images_reject_combined_sizes_over_budget() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("loader-stage-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        // Each 32x32 RGBA picture is 4,096 bytes; two together exceed a 6,000-byte cap.
        write_png(&dir.join("a.png"), 32, [255, 0, 0, 255])?;
        write_png(&dir.join("b.png"), 32, [0, 255, 0, 255])?;

        let mut loader = Loader::new()?;
        loader.stage_budget = 6_000;
        let id = loader.look_job();
        loader.stage_images(id, &dir, vec!["a.png".into(), "b.png".into()]);
        let done = wait_done(&mut loader);
        assert_eq!(done.len(), 1);
        assert!(matches!(&done[0], Done::StagedImages {
            result: Err(_),
            ..
        }));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
