//! Decode look pictures off the event-loop thread and wake `poll` when ready.

use {
    meridian_look::{Error, Pixmap, decode_image},
    rustix::event::{EventfdFlags, eventfd},
    std::{
        collections::HashSet,
        fs::File,
        io::{self, Read, Write},
        os::fd::{AsFd, BorrowedFd},
        path::{Path, PathBuf},
        sync::{Arc, mpsc},
        thread,
    },
};

type Decoded = (u64, PathBuf, String, Result<Arc<Pixmap>, Error>);

pub struct ImageLoader {
    tx: mpsc::Sender<(u64, PathBuf, String)>,
    rx: mpsc::Receiver<Decoded>,
    wake: File,
    generation: u64,
    requested: HashSet<(PathBuf, String)>,
}

impl ImageLoader {
    pub fn new() -> io::Result<Self> {
        let wake = File::from(eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC)?);
        let mut worker_wake = wake.try_clone()?;
        let (tx, work_rx) = mpsc::channel::<(u64, PathBuf, String)>();
        let (done_tx, rx) = mpsc::channel::<Decoded>();
        thread::Builder::new()
            .name("meridian-images".into())
            .spawn(move || {
                while let Ok((generation, folder, src)) = work_rx.recv() {
                    let result = decode_image(&folder, &src);
                    if done_tx.send((generation, folder, src, result)).is_err() {
                        break;
                    }
                    let _ = worker_wake.write(&1u64.to_ne_bytes());
                }
            })?;
        Ok(Self {
            tx,
            rx,
            wake,
            generation: 0,
            requested: HashSet::new(),
        })
    }

    pub fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.requested.clear();
    }

    pub fn request(&mut self, folder: &Path, src: &str) {
        let key = (folder.to_path_buf(), src.to_owned());
        if self.requested.insert(key.clone()) {
            let _ = self.tx.send((self.generation, key.0, key.1));
        }
    }

    pub fn drain(&mut self) -> Vec<(PathBuf, String, Result<Arc<Pixmap>, Error>)> {
        let mut buf = [0u8; 8];
        while self.wake.read(&mut buf).is_ok() {}
        let mut ready = Vec::new();
        while let Ok((generation, folder, src, result)) = self.rx.try_recv() {
            if generation == self.generation {
                ready.push((folder, src, result));
            }
        }
        ready
    }
}

impl AsFd for ImageLoader {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }
}
