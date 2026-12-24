//! One worker per machine shown: a thread that takes screenshots with
//! `sheprd machine screenshot` while some `ui.machine` shows it, decodes
//! each off the main thread, and keeps only the newest as the frame. It
//! wakes the main thread only for a frame that differs from the last, or a
//! change of state; once no element has shown the machine for [`GRACE`],
//! it ends, and nothing runs until one shows it again.

use {
    super::{
        Event,
        command::{self, Target},
    },
    futures::channel::mpsc::UnboundedSender,
    gpui_kit::RenderImage,
    std::{
        collections::HashMap,
        hash::{Hash as _, Hasher as _},
        path::{Path, PathBuf},
        sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError},
        thread,
        time::{Duration, Instant},
    },
};

/// How long a machine stays captured after the last element showing it
/// went: a tab switched away and back keeps its stream.
const GRACE: Duration = Duration::from_secs(1);
/// The waits after a failed screenshot: the first, then each after.
const FIRST_RETRY: Duration = Duration::from_secs(2);
const LATER_RETRY: Duration = Duration::from_secs(5);
/// The largest screenshot read; a guest screen is far smaller.
const MOST_BYTES: u64 = 64 << 20;

/// How the stream of a machine is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Connecting,
    Live,
    Unavailable(String),
}

/// What the main thread draws of a machine.
#[derive(Clone)]
pub(crate) struct Snapshot {
    pub(crate) frame: Option<Arc<RenderImage>>,
    /// The guest's screen, in pixels; zero before the first frame.
    pub(crate) size: (u32, u32),
    pub(crate) status: Status,
}

struct Inner {
    frame: Option<Arc<RenderImage>>,
    size: (u32, u32),
    hash: Option<u64>,
    status: Status,
    /// Some element shows it, at most this often a second.
    shown: Option<f32>,
    /// When the last element showing it went.
    hidden_since: Option<Instant>,
    running: bool,
}

/// A machine's stream, shared by its worker and the main thread.
pub(crate) struct Shared {
    target: Target,
    inner: Mutex<Inner>,
    /// Tells a worker waiting out its grace that an element shows it again.
    shown: Condvar,
}

static MACHINES: LazyLock<Mutex<HashMap<Target, Arc<Shared>>>> = LazyLock::new(Mutex::default);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The stream of `target`, made the first time it is asked for.
pub(crate) fn shared(target: &Target) -> Arc<Shared> {
    lock(&MACHINES)
        .entry(target.clone())
        .or_insert_with(|| {
            Arc::new(Shared {
                target: target.clone(),
                inner: Mutex::new(Inner {
                    frame: None,
                    size: (0, 0),
                    hash: None,
                    status: Status::Connecting,
                    shown: None,
                    hidden_since: None,
                    running: false,
                }),
                shown: Condvar::new(),
            })
        })
        .clone()
}

impl Shared {
    pub(crate) fn snapshot(&self) -> Snapshot {
        let inner = lock(&self.inner);
        Snapshot {
            frame: inner.frame.clone(),
            size: inner.size,
            status: inner.status.clone(),
        }
    }

    /// Shown at `fps` (the most any element showing it asks for), or no
    /// longer shown (`None`). Starts the worker if it is not running.
    pub(crate) fn show(self: &Arc<Self>, fps: Option<f32>, events: &UnboundedSender<Event>) {
        let mut inner = lock(&self.inner);
        let was = inner.shown;
        inner.shown = fps;
        match fps {
            None if was.is_some() => inner.hidden_since = Some(Instant::now()),
            None => {},
            Some(_) => {
                inner.hidden_since = None;
                if !inner.running {
                    inner.running = true;
                    if !matches!(inner.status, Status::Live) {
                        inner.status = Status::Connecting;
                    }
                    let (this, events) = (self.clone(), events.clone());
                    let started = thread::Builder::new()
                        .name(format!("machine-{}", self.target.name))
                        .spawn(move || this.run(&events));
                    if let Err(error) = started {
                        inner.running = false;
                        inner.status = Status::Unavailable(format!("cannot start: {error}"));
                    }
                }
                self.shown.notify_all();
            },
        }
    }

    /// Takes screenshots until no element has shown it for [`GRACE`].
    fn run(&self, events: &UnboundedSender<Event>) {
        let path = scratch(&self.target);
        let mut failures = 0u32;
        while let Some(fps) = self.wait_shown() {
            let started = Instant::now();
            let taken = command::binary().and_then(|binary| {
                command::run(&binary, &command::screenshot(&self.target, &path))?;
                read(&path)
            });
            let pause = match taken {
                Ok(bytes) => {
                    failures = 0;
                    if self.arrived(&bytes) {
                        let _ = events.unbounded_send(Event::Changed(self.target.clone()));
                    }
                    Duration::from_secs_f32(1. / fps).saturating_sub(started.elapsed())
                },
                Err(reason) => {
                    failures += 1;
                    if self.set_status(Status::Unavailable(reason)) {
                        let _ = events.unbounded_send(Event::Changed(self.target.clone()));
                    }
                    if failures == 1 {
                        FIRST_RETRY
                    } else {
                        LATER_RETRY
                    }
                },
            };
            thread::sleep(pause);
        }
        let _ = std::fs::remove_file(&path);
        let _ = events.unbounded_send(Event::Stopped(self.target.clone()));
    }

    /// The rate it is shown at, once some element shows it; `None` (and the
    /// worker marked stopped) once none has for [`GRACE`].
    fn wait_shown(&self) -> Option<f32> {
        let mut inner = lock(&self.inner);
        loop {
            if let Some(fps) = inner.shown {
                return Some(fps);
            }
            let left = inner.hidden_since.map_or(Duration::ZERO, |since| {
                GRACE.saturating_sub(since.elapsed())
            });
            if left.is_zero() {
                inner.running = false;
                return None;
            }
            inner = self
                .shown
                .wait_timeout(inner, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Takes in a screenshot: whether what shows changed.
    fn arrived(&self, bytes: &[u8]) -> bool {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let hash = hasher.finish();
        if lock(&self.inner).hash == Some(hash) {
            return self.set_status(Status::Live);
        }
        match decode(bytes) {
            Ok((frame, size)) => {
                let mut inner = lock(&self.inner);
                inner.frame = Some(frame);
                inner.size = size;
                inner.hash = Some(hash);
                inner.status = Status::Live;
                true
            },
            Err(reason) => self.set_status(Status::Unavailable(reason)),
        }
    }

    /// Whether the status changed.
    fn set_status(&self, status: Status) -> bool {
        let mut inner = lock(&self.inner);
        if inner.status == status {
            return false;
        }
        inner.status = status;
        true
    }
}

/// Where a machine's screenshots land, one file per machine and app.
fn scratch(target: &Target) -> PathBuf {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    target.hash(&mut hasher);
    std::env::temp_dir().join(format!(
        "moonframe-machine-{}-{:016x}.png",
        std::process::id(),
        hasher.finish()
    ))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path)
        .map_err(|error| format!("no screenshot: {error}"))?
        .len();
    if size > MOST_BYTES {
        return Err("the screenshot is too large".to_owned());
    }
    std::fs::read(path).map_err(|error| format!("no screenshot: {error}"))
}

/// A PNG as GPUI draws pictures: BGRA.
fn decode(bytes: &[u8]) -> Result<(Arc<RenderImage>, (u32, u32)), String> {
    let mut pixels = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|error| format!("unreadable screenshot: {error}"))?
        .into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let size = pixels.dimensions();
    Ok((
        Arc::new(RenderImage::new([image::Frame::new(pixels)])),
        size,
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_png_decodes_to_bgra() {
        let mut png = Vec::new();
        let picture = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        picture
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (frame, size) = decode(&png).unwrap();
        assert_eq!(size, (3, 2));
        assert_eq!(&frame.as_bytes(0).unwrap()[..4], &[30, 20, 10, 255]);
        assert!(decode(b"not a png").is_err());
    }
}
