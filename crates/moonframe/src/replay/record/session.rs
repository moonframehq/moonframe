//! Starting, pausing and stopping a recording, and making a film of it. What
//! the shell asks with `app:record` comes here, and `app.recording` says how it
//! stands: the shell draws its mark from that, so nothing records unseen.

use {
    super::{
        RECORDER, RECORDING, Recorder, Stopping, Told, begin, leftover, lock, recorder, words_of,
    },
    crate::{
        app::MoonframeApp,
        replay::{drive, film::take_name},
    },
    futures::{StreamExt as _, channel::mpsc::UnboundedSender},
    gpui_kit::{App, AppContext as _, Context, Entity, Task, Window},
    moonframe_core::{Data, Record},
    moonframe_replay::Take,
    std::{
        cell::RefCell,
        fs,
        io::{BufRead as _, BufReader, ErrorKind, Read as _},
        path::{Path, PathBuf},
        process::Stdio,
        rc::Rc,
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, Instant, SystemTime},
    },
};

/// How often the time shown is told.
const TICK: Duration = Duration::from_secs(1);
/// A long recording's film: this many times faster, without pauses longer than
/// this many seconds.
const DAY_FILM: [&str; 6] = ["--speed", "10", "--quiet", "2", "--rate", "30"];
/// A short one's: as it was, and smooth.
const CLIP_FILM: [&str; 3] = ["--rate", "60", "--once"];

/// The most films that begin in one second.
const NAMES: usize = 99;

thread_local! {
    static SESSION: RefCell<Session> = RefCell::default();
}

/// How recording stands.
#[derive(Default)]
struct Session {
    now: Now,
    /// The user's folder of the app, whose files the window is drawn from.
    own: Option<PathBuf>,
    /// The last long recording, which a film can be made of.
    day: Option<PathBuf>,
    /// The last film.
    film: Option<PathBuf>,
    problem: Option<String>,
}

#[derive(Default)]
enum Now {
    #[default]
    Off,
    On {
        recorder: Rc<Recorder>,
        take: Take,
        folder: PathBuf,
        /// Tells the time.
        _tick: Task<()>,
    },
    /// Writing it out, then making a film.
    Saving { percent: u8, _task: Task<()> },
}

impl Session {
    /// The clip being recorded.
    fn clip(&mut self) -> Option<PathBuf> {
        match &self.now {
            Now::On {
                take: Take::Clip,
                folder,
                ..
            } => Some(folder.clone()),
            _ => None,
        }
    }

    /// What `app.recording` says.
    fn data(&self) -> Data {
        let mut said = vec![(
            "state",
            Data::from(match &self.now {
                Now::Off => "off",
                Now::On { recorder, .. } if recorder.paused.get().is_some() => "paused",
                Now::On { .. } => "recording",
                Now::Saving { .. } => "saving",
            }),
        )];
        match &self.now {
            Now::Off => {},
            Now::On { recorder, take, .. } => {
                let seconds = recorder.time(Instant::now()) / 1000;
                let bytes = recorder.shared.bytes.load(Ordering::Relaxed);
                said.extend([
                    ("take", name(*take).into()),
                    ("seconds", Data::Integer(seconds as i64)),
                    ("bytes", Data::Integer(bytes as i64)),
                ]);
            },
            Now::Saving { percent, .. } => {
                said.push(("percent", Data::Integer(i64::from(*percent))));
            },
        }
        let film = self.film.as_deref().and_then(Path::file_name);
        if let Some(film) = film {
            said.push(("film", film.to_string_lossy().as_ref().into()));
        }
        if self.day.is_some() {
            said.push(("day", Data::Bool(true)));
        }
        if let Some(problem) = &self.problem {
            said.push(("problem", problem.as_str().into()));
        }
        Data::map(said)
    }
}

fn name(take: Take) -> &'static str {
    match take {
        Take::Day => "day",
        Take::Clip => leftover::CLIP,
    }
}

fn with<R>(f: impl FnOnce(&mut Session) -> R) -> R {
    SESSION.with_borrow_mut(f)
}

/// What a recording made now is called: when it began.
fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H.%M.%S").to_string()
}

/// A recording's folder, which no other one ever has, whichever window or
/// process began it in the same second: one that fails is deleted.
fn folder_name(take: Take) -> String {
    static BEGUN: AtomicU64 = AtomicU64::new(0);
    let begun = BEGUN.fetch_add(1, Ordering::Relaxed);
    let process = std::process::id();
    format!("{} {process}-{begun} {}", stamp(), name(take))
}

/// Where the films go: beside the user's own.
fn films() -> Result<PathBuf, String> {
    if let Some(folder) = drive::setting("MOONFRAME_RECORD_FILMS") {
        return Ok(PathBuf::from(folder));
    }
    let home = std::env::var_os("HOME").ok_or("no home folder to keep a film in")?;
    Ok(PathBuf::from(home).join("Movies").join(crate::title()))
}

/// Where this app's recordings go.
fn recordings() -> PathBuf {
    moonframe_packages::paths::state_dir()
        .join("recordings")
        .join(crate::app_id())
}

/// Says that the window can be recorded, and begins where the environment
/// asks for it.
pub(crate) fn start(
    app: &Entity<MoonframeApp>,
    own: Option<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) {
    with(|session| session.own = own);
    let asked = drive::setting("MOONFRAME_RECORD").map(PathBuf::from);
    app.update(cx, |app, cx| match asked {
        Some(folder) if folder.is_absolute() => app.record_to(Take::Day, folder, cx),
        Some(_) => eprintln!("MOONFRAME_RECORD: not an absolute path"),
        None => app.tell_recording(cx),
    });
    cx.background_spawn(async { leftover::sweep(&recordings(), SystemTime::now()) })
        .detach();
    cx.on_app_quit(|cx| {
        let clip = with(Session::clip);
        let ended = finish();
        cx.background_spawn(async move {
            let ended = ended.map_or(Ok(()), Stopping::wait);
            // Nobody is left to make a film of it.
            let gone = clip.map_or(Ok(()), |folder| leftover::forget(&folder));
            if let Err(problem) = ended.and(gone) {
                tracing::warn!("{problem}");
            }
        })
    })
    .detach();
    drive::start(app, window, cx);
}

/// Ends what records now, without a film; what to wait on, elsewhere.
pub(in crate::replay) fn finish() -> Option<Stopping> {
    let recorder = RECORDER.take()?;
    Some(recorder.stop(false))
}

impl MoonframeApp {
    fn tell_recording(&mut self, cx: &mut Context<Self>) {
        let data = with(|session| session.data());
        self.published(RECORDING, data, cx);
    }

    /// Does what the shell asked with `app:record`.
    pub(crate) fn record_request(&mut self, asked: Record, cx: &mut Context<Self>) {
        match asked {
            Record::Clip => self.record(Take::Clip, cx),
            Record::Day => self.record(Take::Day, cx),
            Record::Menu => {
                if let Some(recorder) = recorder() {
                    recorder.opened_controls();
                }
            },
            Record::Pause => {
                if let Some(recorder) = recorder() {
                    recorder.pause();
                    self.workspace.end_witness();
                }
            },
            Record::Resume => {
                let resumed = recorder().filter(|recorder| recorder.paused.get().is_some());
                if let Some(recorder) = resumed {
                    recorder.resume();
                    // What changed meanwhile.
                    self.tell_all(cx);
                    super::reloaded();
                }
            },
            Record::Stop => self.stop_recording(true, cx),
            Record::Discard => self.stop_recording(false, cx),
            Record::Film => {
                let day = with(|session| session.day.clone());
                if let Some(folder) = day {
                    self.make_film(None, Take::Day, folder, cx);
                }
            },
            Record::Show => {
                if let Some(film) = with(|session| session.film.clone()) {
                    cx.background_spawn(async move { crate::build::reveal(&film) })
                        .detach();
                }
            },
        }
        self.tell_recording(cx);
    }

    /// Tells what records now all the window is drawn from, and from here on
    /// what changes of it.
    pub(crate) fn tell_all(&mut self, cx: &mut Context<Self>) {
        self.workspace.witness(Box::new(Told));
        for (key, owner, words) in self.inputs.recordable(self.main_window(), cx) {
            if self.workspace.is_kept(&owner) {
                words_of(key, words);
            }
        }
    }

    fn record(&mut self, take: Take, cx: &mut Context<Self>) {
        let folder = recordings().join(folder_name(take));
        self.record_to(take, folder, cx);
    }

    fn record_to(&mut self, take: Take, folder: PathBuf, cx: &mut Context<Self>) {
        if !with(|session| matches!(session.now, Now::Off)) {
            return;
        }
        let own = with(|session| session.own.clone());
        let begun = begin(folder.clone(), take, own, self.main_window());
        let recorder = match begun {
            Ok(recorder) => recorder,
            Err(problem) => {
                with(|session| session.problem = Some(problem));
                return self.tell_recording(cx);
            },
        };
        self.tell_all(cx);
        recorder.start();
        let tick = cx.spawn(async move |app, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if app.update(cx, Self::record_tick).is_err() {
                    return;
                }
            }
        });
        with(|session| {
            session.problem = None;
            session.film = None;
            session.now = Now::On {
                recorder,
                take,
                folder,
                _tick: tick,
            };
        });
        self.tell_recording(cx);
        // The pointer is heard from the next frame on.
        cx.notify();
    }

    fn record_tick(&mut self, cx: &mut Context<Self>) {
        let Some(recorder) = recorder().filter(|recorder| recorder.paused.get().is_none()) else {
            return;
        };
        let problem = lock(&recorder.shared.problem).take();
        if let Some(problem) = problem {
            self.workspace.end_witness();
            RECORDER.take();
            let clip = with(|session| {
                let clip = session.clip();
                session.problem = Some(problem);
                session.now = Now::Off;
                clip
            });
            if let Some(folder) = clip {
                cx.background_spawn(async move { leftover::forget(&folder) })
                    .detach();
            }
        }
        self.tell_recording(cx);
    }

    fn stop_recording(&mut self, keep: bool, cx: &mut Context<Self>) {
        let on = with(|session| match std::mem::take(&mut session.now) {
            Now::On {
                recorder,
                take,
                folder,
                ..
            } => Some((recorder, take, folder)),
            other => {
                session.now = other;
                None
            },
        });
        let Some((recorder, take, folder)) = on else {
            return;
        };
        self.workspace.end_witness();
        RECORDER.take();
        let stopping = recorder.stop(true);
        match (keep, take) {
            (true, Take::Clip) => self.make_film(Some(stopping), take, folder, cx),
            (true, Take::Day) => self.after(
                cx,
                move |_| stopping.wait().map(|()| folder),
                |session, day| session.day = Some(day),
            ),
            (false, _) => self.after(
                cx,
                move |_| {
                    // Whatever was written goes.
                    let ended = stopping.wait();
                    leftover::forget(&folder).and(ended)
                },
                |_, ()| {},
            ),
        }
    }

    /// Makes a film of the recording in `folder`, once it is written out. The
    /// recording of a clip, which holds what was said, goes with that.
    fn make_film(
        &mut self,
        stopping: Option<Stopping>,
        take: Take,
        folder: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.after(
            cx,
            move |tell| {
                let ended = stopping.map_or(Ok(()), Stopping::wait);
                let film = ended.and_then(|()| film(&folder, take, tell));
                if take == Take::Clip {
                    // The film's process did, unless it never began.
                    leftover::forget(&folder)?;
                }
                film
            },
            |session, film| session.film = Some(film),
        );
    }

    /// Does `work` elsewhere, saying how far it is, then `then` with what came
    /// of it.
    fn after<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&UnboundedSender<u8>) -> Result<T, String> + Send + 'static,
        then: impl FnOnce(&mut Session, T) + 'static,
    ) {
        let (tell, mut told) = futures::channel::mpsc::unbounded();
        let work = cx.background_spawn(async move { work(&tell) });
        let task = cx.spawn(async move |app, cx| {
            while let Some(at) = told.next().await {
                let _ = app.update(cx, |app, cx| {
                    with(|session| {
                        if let Now::Saving { percent, .. } = &mut session.now {
                            *percent = at;
                        }
                    });
                    app.tell_recording(cx);
                });
            }
            let done = work.await;
            let _ = app.update(cx, |app, cx| {
                // This very task is in it: it ends after what it still does.
                let ended = with(|session| {
                    match done {
                        Ok(done) => then(session, done),
                        Err(problem) => session.problem = Some(problem),
                    }
                    std::mem::take(&mut session.now)
                });
                app.tell_recording(cx);
                if let Now::Saving { _task: task, .. } = ended {
                    task.detach();
                }
            });
        });
        with(|session| {
            session.problem = None;
            session.now = Now::Saving {
                percent: 0,
                _task: task,
            };
        });
        self.tell_recording(cx);
    }
}

/// Has another process of this app draw the recording in `folder` as a film,
/// so that a window that is used never waits for one that is drawn.
fn film(folder: &Path, take: Take, tell: &UnboundedSender<u8>) -> Result<PathBuf, String> {
    let films = films()?;
    fs::create_dir_all(&films).map_err(|error| format!("{}: {error}", films.display()))?;
    let film = name_in(&films, &stamp())?;
    let made = film_to(&film, folder, take, tell);
    if made.is_err() {
        // The name was taken for it, and the other process may be gone.
        let _ = fs::remove_file(&film);
    }
    made.map(|()| film)
}

/// A film's name in `films` that nothing has, taken: `stamp`, or that with a
/// number when another app began one in the same second.
fn name_in(films: &Path, stamp: &str) -> Result<PathBuf, String> {
    let names = std::iter::once(stamp.to_owned())
        .chain((2..=NAMES).map(|number| format!("{stamp} {number}")));
    for name in names {
        let film = films.join(format!("{name}.mp4"));
        match take_name(&film) {
            Ok(()) => return Ok(film),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("{}: {error}", film.display())),
        }
    }
    Err(format!("too many films of {stamp} in {}", films.display()))
}

/// Has the other process make `film`, whose name is taken.
fn film_to(
    film: &Path,
    folder: &Path,
    take: Take,
    tell: &UnboundedSender<u8>,
) -> Result<(), String> {
    let mut command = crate::variants::Run::this_run()?.again();
    command
        .args(["replay", "film"])
        .arg(folder)
        .arg("--out")
        .arg(film)
        .args(["--taken", "--progress"])
        .args(match take {
            Take::Clip => CLIP_FILM.as_slice(),
            Take::Day => DAY_FILM.as_slice(),
        })
        // It draws a recording, and makes none.
        .env_remove("MOONFRAME_RECORD")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let mut errors = child.stderr.take().ok_or("no errors to read")?;
    let said = std::thread::spawn(move || {
        let mut said = String::new();
        let _ = errors.read_to_string(&mut said);
        said
    });
    let lines = child.stdout.take().map(BufReader::new);
    for line in lines.into_iter().flat_map(BufReader::lines) {
        let Ok(line) = line else {
            break;
        };
        if let Some(percent) = line.strip_prefix(crate::replay::PROGRESS)
            && let Ok(percent) = percent.trim().parse()
        {
            let _ = tell.unbounded_send(percent);
        }
    }
    let ended = child.wait().map_err(|error| error.to_string())?;
    let said = said.join().unwrap_or_default();
    if ended.success() {
        return Ok(());
    }
    let last = said.lines().rfind(|line| !line.trim().is_empty());
    Err(last.unwrap_or("the film was not made").trim().to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn recordings_of_one_second_have_folders_of_their_own() {
        let (one, other) = (folder_name(Take::Clip), folder_name(Take::Clip));
        assert_ne!(one, other);
        // As the sweep of those left behind knows them.
        assert!(one.ends_with(&format!(" {}", leftover::CLIP)));
    }

    #[test]
    fn films_of_one_second_have_names_of_their_own() {
        let films = tempfile::tempdir().unwrap();
        let first = name_in(films.path(), "now").unwrap();
        let second = name_in(films.path(), "now").unwrap();
        assert_eq!(first, films.path().join("now.mp4"));
        assert_eq!(second, films.path().join("now 2.mp4"));
        assert!(name_in(&films.path().join("none"), "now").is_err());
    }
}
