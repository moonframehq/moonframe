//! The map's film (`film` in `AgentMapProps`): made on threads of its own
//! into the .mp4 the user just named in a save panel, while the mod hears how
//! far it is. Pictures are drawn a few at once and encoded in their order.

use {
    crate::{hosted::Messenger, render::images},
    futures::channel::oneshot,
    gpui_kit::App,
    moonframe_agent_map::view::Film,
    moonframe_core::Data,
    std::{
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    },
};

/// How often the mod hears of it.
const TELL: Duration = Duration::from_millis(100);
/// The most pictures drawn at once, each several megabytes.
#[cfg(target_os = "macos")]
const AT_ONCE: usize = 6;

/// What the `film` prop asks.
pub(super) struct Asked {
    pub(super) seq: Data,
    pub(super) names: bool,
    to: PathBuf,
}

impl Asked {
    pub(super) fn read(film: &Data) -> Option<Self> {
        Some(Self {
            seq: film.get("seq").filter(|seq| **seq != Data::Nil)?.clone(),
            names: !matches!(film.get("names"), Some(Data::Bool(false))),
            to: film
                .get("to")
                .and_then(Data::as_str)
                .map(PathBuf::from)
                .unwrap_or_default(),
        })
    }

    /// Whether the user just named that file for the mod `owner`: a path in a
    /// prop proves nothing. It holds once.
    pub(super) fn may(&self, owner: &str) -> bool {
        self.to.is_absolute() && moonframe_providers::take_save(owner, &self.to)
    }
}

/// One being made: dropped, it stops and leaves no file.
pub(super) struct Making {
    pub(super) seq: Data,
    stop: Arc<AtomicBool>,
}

impl Drop for Making {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub(super) fn told(seq: &Data, what: &str, value: Data) -> Data {
    let body = Data::map([(what, value), ("seq", seq.clone())]);
    Data::map([("film", body)])
}

pub(super) fn make(asked: Asked, film: Film, messenger: Messenger, cx: &mut App) -> Making {
    let stop = Arc::new(AtomicBool::new(false));
    let making = Making {
        seq: asked.seq.clone(),
        stop: Arc::clone(&stop),
    };
    let Asked { seq, to, .. } = asked;
    let (finish, finished) = oneshot::channel();
    let started = std::thread::Builder::new()
        .name("agent-map-film".to_owned())
        .spawn({
            let (teller, seq, to) = (messenger.clone(), seq.clone(), to.clone());
            move || {
                let mut last = Instant::now();
                let far = |part: f64| {
                    if last.elapsed() >= TELL {
                        last = Instant::now();
                        teller.send(told(&seq, "progress", Data::Number(part)));
                    }
                };
                let done = write(film, &to, &stop, far).map(|()| images::find_grants(&[to]));
                if !stop.load(Ordering::Relaxed) {
                    let _ = finish.send(done);
                }
            }
        });
    if let Err(error) = started {
        messenger.send(told(&seq, "error", Data::String(error.to_string())));
        return making;
    }
    // Stopped, it says nothing more.
    cx.spawn(async move |_| {
        let Ok(done) = finished.await else {
            return;
        };
        messenger.send(match done {
            Ok(file) => {
                // The mod's own work, which it may hand to `app:share`.
                images::grant_resolved(messenger.owner(), file);
                told(
                    &seq,
                    "path",
                    Data::String(to.to_string_lossy().into_owned()),
                )
            },
            Err(problem) => told(&seq, "error", Data::String(problem)),
        });
    })
    .detach();
    making
}

/// Writes the film beside `to`, then moves it there whole: one that fails or
/// is stopped leaves the file there was.
#[cfg(target_os = "macos")]
fn write(
    mut film: Film,
    to: &std::path::Path,
    stop: &AtomicBool,
    mut far: impl FnMut(f64),
) -> Result<(), String> {
    let folder = to.parent().ok_or("not a file's path")?;
    let kept = tempfile::Builder::new()
        .prefix(".moonframe-film-")
        .tempdir_in(folder)
        .map_err(|error| error.to_string())?;
    let made = kept.path().join("film.mp4");
    let (size, frames, renderer) = (film.size(), film.frames(), film.renderer());
    let mut movie = crate::movie::Movie::new(&made, size, film.rate())?;
    // Half the cores, so that the window keeps its own.
    let cores = std::thread::available_parallelism().map_or(2, usize::from);
    let at_once = (cores / 2).clamp(1, AT_ONCE);
    let mut done = 0;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("stopped".to_owned());
        }
        let pictures: Vec<String> = std::iter::from_fn(|| film.picture())
            .take(at_once)
            .collect();
        if pictures.is_empty() {
            break;
        }
        let drawn: Vec<Result<Vec<u8>, String>> = std::thread::scope(|scope| {
            let threads: Vec<_> = pictures
                .iter()
                .map(|picture| {
                    let renderer = &renderer;
                    scope.spawn(move || moonframe_agent_map::view::draw(picture, size, renderer))
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| {
                    let drawn = thread.join();
                    drawn.unwrap_or_else(|_| Err("a picture could not be drawn".to_owned()))
                })
                .collect()
        });
        for picture in drawn {
            movie.add(&picture?)?;
            done += 1;
        }
        far(done as f64 / frames as f64);
    }
    movie.finish()?;
    // Whoever could not read the file it replaces cannot read it either.
    let before = std::fs::symlink_metadata(to).ok();
    if let Some(before) = before.filter(std::fs::Metadata::is_file) {
        let kept = std::fs::set_permissions(&made, before.permissions());
        kept.map_err(|error| error.to_string())?;
    }
    // The encoder takes a while to finish, and it may be stopped meanwhile.
    if stop.load(Ordering::Relaxed) {
        return Err("stopped".to_owned());
    }
    // What the user agreed to replace was asked in the panel.
    std::fs::rename(&made, to).map_err(|error| error.to_string())
}

#[cfg(not(target_os = "macos"))]
fn write(_: Film, _: &std::path::Path, _: &AtomicBool, _: impl FnMut(f64)) -> Result<(), String> {
    Err("films are made on a Mac only".to_owned())
}

#[cfg(all(test, target_os = "macos"))]
#[path = "film_tests.rs"]
mod tests;
