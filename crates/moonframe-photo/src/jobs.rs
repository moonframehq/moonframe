//! Background work. A fresh return channel per page prevents a late result
//! from ever attaching to a different folder, page or location setting.
use {
    super::{
        catalogue::Catalogue,
        files,
        film::Recipe,
        library::{self, Library, Thumb},
        process,
    },
    image::Rgb32FImage,
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
    },
};

type Tile = (usize, Result<Thumb, String>);
#[derive(Default)]
pub(super) struct Tiles(Option<mpsc::Receiver<Tile>>);

impl Tiles {
    pub fn start(&mut self, lib: &mut Library, root: &Path, host: &Handle) {
        lib.stop.store(true, Ordering::Relaxed);
        lib.stop = Arc::default();
        let stop = lib.stop.clone();
        let location = lib.location;
        let work: Vec<_> = lib
            .visible()
            .into_iter()
            .filter(|i| lib.entries[*i].thumb.is_none())
            .map(|i| (i, lib.entries[i].path.clone()))
            .collect();
        let root = root.to_owned();
        let (tx, rx) = mpsc::channel();
        self.0 = Some(rx);
        if work.is_empty() {
            return;
        }
        let host = host.clone();
        std::thread::spawn(move || {
            // Even rapid page changes can leave at most one full-sized decode
            // resident. Only thumbnail workers ever take this lock.
            static DECODE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            for (i, path) in work {
                let guard = DECODE
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let thumb = library::thumbnail(&path, &root, location);
                drop(guard);
                if tx.send((i, thumb)).is_err() {
                    return;
                }
                host.wake();
            }
        });
    }

    pub fn drain(&self, lib: &mut Library, db: &Catalogue) -> Result<bool, String> {
        let Some(rx) = &self.0 else {
            return Ok(false);
        };
        let mut changed = false;
        for (i, result) in rx.try_iter() {
            let Some(entry) = lib.entries.get_mut(i) else {
                continue;
            };
            changed = true;
            let Ok(tile) = result else {
                entry.broken = true;
                continue;
            };
            if library::stamp(&entry.path) != tile.stamp {
                entry.broken = true;
                continue;
            }
            db.record(&tile.id, &entry.path, &tile.stamp)?;
            entry.notes = db.notes(&tile.id)?;
            entry.id = Some(tile.id);
            entry.thumb = Some(tile.file);
            entry.gps = tile.gps;
            entry.broken = false;
        }
        Ok(changed)
    }
}

pub(super) enum Source {
    Loaded(Arc<Rgb32FImage>),
    File(PathBuf, String),
}

pub(super) struct Output {
    pub source: Source,
    pub recipe: Recipe,
    pub path: PathBuf,
}

impl Output {
    fn run(self, metadata: bool, stop: &AtomicBool) -> Result<(), String> {
        let src = match self.source {
            Source::Loaded(image) => image,
            Source::File(path, id) => {
                let bytes = files::read(&path)?;
                if files::identity(&bytes) != id {
                    return Err("Source changed. Reopen its folder.".into());
                }
                Arc::new(files::decode(&bytes, &path)?)
            },
        };
        let linear = process::render(&src, self.recipe, stop)?;
        drop(src);
        let image = process::encode(&linear, self.recipe.space);
        drop(linear);
        files::export(&self.path, &image, self.recipe, metadata, stop)
    }
}

#[derive(Default)]
pub(super) struct Exports {
    pub(super) stop: Arc<AtomicBool>,
    rx: Option<mpsc::Receiver<Value>>,
    pub status: Option<Value>,
}

impl Drop for Exports {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Exports {
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    pub fn start(&mut self, items: Vec<Output>, metadata: bool, host: &Handle) -> Value {
        let total = items.len();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.stop = Arc::default();
        let stop = self.stop.clone();
        let host = host.clone();
        std::thread::spawn(move || {
            let mut results = vec![];
            for item in items {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let name = item
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let error = item.run(metadata, &stop).err();
                results.push(json!({"name":name,"error":error}));
                if tx
                    .send(json!({"done":false,"total":total,"items":results}))
                    .is_err()
                {
                    return;
                }
                host.wake();
            }
            let _=tx.send(json!({"done":true,"total":total,"items":results,"cancelled":stop.load(Ordering::Relaxed)}));
            host.wake();
        });
        let status = json!({"done":false,"total":total,"items":[]});
        self.status = Some(status.clone());
        json!({"started":true,"job":status})
    }

    pub fn drain(&mut self) -> Option<Value> {
        let value = self.rx.as_ref()?.try_iter().last()?;
        if value["done"] == true {
            self.rx = None;
        }
        self.status = Some(value.clone());
        Some(json!({"job":value}))
    }
}

pub(super) enum Input {
    Browse(PathBuf),
    Card(PathBuf),
    Picked(Vec<PathBuf>),
    Roll,
    #[cfg(target_os = "macos")]
    Apple {
        camera: bool,
    },
}

#[derive(Default)]
pub(super) struct Indexer {
    pub(super) stop: Arc<AtomicBool>,
    rx: Option<mpsc::Receiver<Result<Library, String>>>,
}

pub(super) enum Indexed {
    Loaded(Library),
    Cancelled,
}

impl Drop for Indexer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Indexer {
    // Keep the receiver until the import worker has returned from the
    // chooser and dropped its staging directory. No second picker can race it.
    pub fn cancel(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.drain();
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    pub fn start(&mut self, host: &Handle, root: &Path, input: Input) -> Result<(), String> {
        if self.busy() {
            return Err("An import is already in progress.".into());
        }
        let state = root.to_owned();
        let host = host.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.stop = Arc::default();
        let stop = self.stop.clone();
        std::thread::spawn(move || {
            let result = (|| {
                let paths = match input {
                    Input::Browse(path) => library::folder(&path, &stop)?,
                    Input::Card(path) => {
                        library::ingest(library::folder(&path, &stop)?, &state, &stop)?
                    },
                    Input::Picked(paths) => library::ingest(paths, &state, &stop)?,
                    Input::Roll => {
                        let dir = state
                            .join("originals")
                            .canonicalize()
                            .map_err(|_| "Import photos first.")?;
                        library::folder(&dir, &stop)?
                    },
                    #[cfg(target_os = "macos")]
                    Input::Apple { camera } => {
                        let stage = super::apple::pick(camera, &state, &stop)?;
                        let ready = stage
                            .path()
                            .join("ready")
                            .canonicalize()
                            .map_err(|_| "No staged downloads.")?;
                        library::ingest(library::folder(&ready, &stop)?, &state, &stop)?
                    },
                };
                if stop.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                Library::new(paths, &Catalogue::open(&state)?, &stop)
            })();
            if tx.send(result).is_ok() {
                host.wake();
            }
        });
        Ok(())
    }

    pub fn drain(&mut self) -> Option<Result<Indexed, String>> {
        let result = match self.rx.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("The import worker stopped.".into()),
        };
        self.rx = None;
        if self.stop.load(Ordering::Acquire) {
            return Some(Ok(Indexed::Cancelled));
        }
        Some(result.map(Indexed::Loaded))
    }
}

#[test]
#[allow(clippy::unwrap_used)]
fn cancelling_waits_for_the_chooser_and_discards_a_racing_result() {
    let (tx, rx) = mpsc::channel();
    let mut indexer = Indexer {
        rx: Some(rx),
        stop: Arc::default(),
    };
    indexer.cancel();
    assert!(indexer.busy());
    assert!(indexer.stop.load(Ordering::Acquire));
    assert!(indexer.drain().is_none());
    assert!(indexer.busy());
    tx.send(Ok(Library::default())).unwrap();
    assert!(matches!(indexer.drain(), Some(Ok(Indexed::Cancelled))));
    assert!(!indexer.busy());
    assert!(indexer.drain().is_none());
}
