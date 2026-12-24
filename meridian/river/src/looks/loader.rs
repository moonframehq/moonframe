//! Load look sources and decode pictures off the event-loop thread.

use {
    meridian_look::{Error, LookSources, Pixmap, decode_image, read_sources},
    rustix::event::{EventfdFlags, eventfd},
    std::{
        collections::HashSet,
        fs::{self, File},
        io::{self, Read, Write},
        os::fd::{AsFd, BorrowedFd},
        path::{Path, PathBuf},
        sync::{Arc, mpsc},
        thread,
    },
};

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
    StageImage {
        id: u64,
        folder: PathBuf,
        src: String,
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
    StageImage {
        id: u64,
        src: String,
        result: Result<Arc<Pixmap>, Error>,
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
    StageImage {
        id: u64,
        src: String,
        result: Result<Arc<Pixmap>, Error>,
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

pub struct Loader {
    tx: mpsc::Sender<Work>,
    rx: mpsc::Receiver<RawDone>,
    wake: File,
    look_job: u64,
    image_gen: u64,
    in_flight: HashSet<(PathBuf, String)>,
    failed: HashSet<(PathBuf, String)>,
}

impl Loader {
    pub fn new() -> io::Result<Self> {
        let wake = File::from(eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC)?);
        let mut worker_wake = wake.try_clone()?;
        let (tx, work_rx) = mpsc::channel::<Work>();
        let (done_tx, rx) = mpsc::channel::<RawDone>();
        thread::Builder::new()
            .name("meridian-loader".into())
            .spawn(move || {
                while let Ok(work) = work_rx.recv() {
                    let done = match work {
                        Work::LoadLook { id, root, name } => {
                            let result = read_sources(&root.join(&name));
                            RawDone::LookSources { id, name, result }
                        },
                        Work::NextLook { id, root, current } => {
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
                        Work::StageImage { id, folder, src } => {
                            let result = decode_image(&folder, &src);
                            RawDone::StageImage { id, src, result }
                        },
                        Work::Image {
                            generation,
                            folder,
                            src,
                        } => {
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
            image_gen: 0,
            in_flight: HashSet::new(),
            failed: HashSet::new(),
        })
    }

    pub fn look_job(&self) -> u64 {
        self.look_job
    }

    pub fn load_look(&mut self, root: &Path, name: &str) -> u64 {
        self.look_job = self.look_job.wrapping_add(1);
        let _ = self.tx.send(Work::LoadLook {
            id: self.look_job,
            root: root.to_path_buf(),
            name: name.to_owned(),
        });
        self.look_job
    }

    pub fn next_look(&mut self, root: &Path, current: &str) -> u64 {
        self.look_job = self.look_job.wrapping_add(1);
        let _ = self.tx.send(Work::NextLook {
            id: self.look_job,
            root: root.to_path_buf(),
            current: current.to_owned(),
        });
        self.look_job
    }

    pub fn stage_image(&mut self, id: u64, folder: &Path, src: &str) {
        let _ = self.tx.send(Work::StageImage {
            id,
            folder: folder.to_path_buf(),
            src: src.to_owned(),
        });
    }

    pub fn bump_images(&mut self) {
        self.image_gen = self.image_gen.wrapping_add(1);
        self.in_flight.clear();
        self.failed.clear();
    }

    /// Queue a picture decode if it is not already running or known broken.
    /// Completed entries are removed on drain so evicted pictures can reload.
    pub fn request_image(&mut self, folder: &Path, src: &str) {
        let key = (folder.to_path_buf(), src.to_owned());
        if self.failed.contains(&key) || !self.in_flight.insert(key.clone()) {
            return;
        }
        let _ = self.tx.send(Work::Image {
            generation: self.image_gen,
            folder: key.0,
            src: key.1,
        });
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
                RawDone::StageImage { id, src, result } => {
                    if id == self.look_job {
                        ready.push(Done::StageImage { id, src, result });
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
                        self.in_flight.remove(&key);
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

    #[test]
    fn completed_image_can_be_requested_again_after_eviction()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("loader-evict-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let mut map = Pixmap::new(4, 4).ok_or("empty pixmap")?;
        for pixel in map.data_mut().as_chunks_mut::<4>().0 {
            *pixel = [10, 20, 30, 255];
        }
        map.save_png(dir.join("pic.png"))?;

        let mut loader = Loader::new()?;
        // Duplicate while in flight should only produce one result; after drain it can reload.
        loader.request_image(&dir, "pic.png");
        loader.request_image(&dir, "pic.png");
        let first = wait_done(&mut loader);
        assert_eq!(first.len(), 1);
        assert!(matches!(&first[0], Done::Image { result: Ok(_), .. }));

        // Simulate cache eviction: requesting the same picture again must succeed.
        loader.request_image(&dir, "pic.png");
        let second = wait_done(&mut loader);
        assert_eq!(second.len(), 1);
        assert!(matches!(&second[0], Done::Image { result: Ok(_), .. }));

        // A missing picture fails once and is not retried until bump_images().
        loader.request_image(&dir, "missing.png");
        let bad = wait_done(&mut loader);
        assert_eq!(bad.len(), 1);
        assert!(matches!(&bad[0], Done::Image { result: Err(_), .. }));
        loader.request_image(&dir, "missing.png");
        assert!(loader.in_flight.is_empty());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
