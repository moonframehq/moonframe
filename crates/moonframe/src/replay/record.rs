//! Recording: the main thread only hands values on, and a thread of its own
//! ([`writing`]) finds what changed, writes it down and packs it. When that
//! thread falls behind, the newest value of each key waits for it; only what
//! the pointer did can be left out.
//!
//! One window is recorded at a time, the app's main one, and all of this but
//! the writing happens on the main thread.

// keep-sorted start
mod leftover;
mod session;
mod writing;
// keep-sorted end

pub(crate) use session::start;
pub(super) use {
    leftover::{forget, hold},
    session::finish,
};

use {
    gpui_kit::{
        App, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta,
        ScrollEvent, Styled as _, Window, WindowId, canvas,
    },
    image::RgbaImage,
    moonframe_core::{Data, Witness, Witnessed, WitnessedLook},
    moonframe_replay::{Button, Event, Look, Take},
    std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        path::PathBuf,
        rc::Rc,
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicBool, AtomicU64, Ordering},
            mpsc::{self, SyncSender, TrySendError},
        },
        time::{Duration, Instant},
    },
};

/// Values waiting to be written, before they are left out.
const WAITING: usize = 4096;
/// The longest a recording may take to be written out.
const PATIENCE: Duration = Duration::from_secs(10);
/// What of the host's says how a recording stands, which is not part of one.
pub(crate) const RECORDING: &str = "recording";
/// The chats' data: large, and told for every word of an answer.
const CHAT: &str = "chat";

thread_local! {
    /// What records now. The main thread's.
    static RECORDER: RefCell<Option<Rc<Recorder>>> = const { RefCell::new(None) };
}

fn recorder() -> Option<Rc<Recorder>> {
    RECORDER.with_borrow(Clone::clone)
}

/// What the window is drawn from, of which only the newest value counts.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Of {
    Field(String),
    Host(String),
    Look,
    Move,
    Sources,
    State(String),
}

enum Heard {
    Host(String, Witnessed),
    /// The chats' data changed: the newest is in [`Shared::chat`].
    Chat,
    State(String, Data),
    Event(Event),
    Picture(RgbaImage),
    /// The user's own files may have changed.
    Reloaded,
    Stop(mpsc::Sender<()>),
}

impl Heard {
    /// What a later value of the same makes up for; `None` for what happened
    /// once.
    fn of(&self) -> Option<Of> {
        Some(match self {
            Self::Chat => Of::Host(CHAT.to_owned()),
            Self::Host(key, _) | Self::Event(Event::HostGone(key)) => Of::Host(key.clone()),
            Self::State(key, _) => Of::State(key.clone()),
            Self::Event(Event::Field(key, _)) => Of::Field(key.clone()),
            Self::Event(Event::Look(_)) => Of::Look,
            Self::Event(Event::Move(..)) => Of::Move,
            Self::Reloaded => Of::Sources,
            _ => return None,
        })
    }
}

/// The newest values there was no room for. The writer takes them once it has
/// caught up, so that none stays lost.
type Late = HashMap<Of, (u64, Heard)>;

/// What the main thread and the writer share.
#[derive(Default)]
struct Shared {
    late: Mutex<Late>,
    any_late: AtomicBool,
    /// The newest of the chats' data, until the writer takes it: ones it had
    /// no time for in between are never looked at.
    chat: Mutex<Option<(u64, Witnessed)>>,
    /// The size of the log so far.
    bytes: AtomicU64,
    /// Why nothing more is written, if something went wrong.
    problem: Mutex<Option<String>>,
}

/// A lock is held only to take or put one value.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// The values there was no room for, oldest first.
    fn take_late(&self) -> Vec<(u64, Heard)> {
        if !self.any_late.swap(false, Ordering::Relaxed) {
            return Vec::new();
        }
        let mut late: Vec<_> = lock(&self.late).drain().map(|(_, heard)| heard).collect();
        late.sort_by_key(|(at, _)| *at);
        late
    }
}

struct Recorder {
    tell: SyncSender<(u64, Heard)>,
    shared: Arc<Shared>,
    /// The one window it is of.
    window: WindowId,
    /// When it began, later by as long as it was paused. `None` while it is
    /// told how the window is: all of that is at time 0, so that a film's first
    /// picture is of the window and not of an empty one.
    began: Cell<Option<Instant>>,
    paused: Cell<Option<Instant>>,
    /// When a button was last pressed, and when the press that opened the
    /// controls was.
    pressed: Cell<u64>,
    controls: Cell<Option<u64>>,
    /// What it cost the main thread, and how many values it was told.
    spent: Cell<Duration>,
    longest: Cell<Duration>,
    told: Cell<u64>,
    /// What happened once and found no room.
    left_out: Cell<u64>,
}

impl Recorder {
    fn new(tell: SyncSender<(u64, Heard)>, shared: Arc<Shared>, window: WindowId) -> Self {
        Self {
            tell,
            shared,
            window,
            began: Cell::default(),
            paused: Cell::default(),
            pressed: Cell::default(),
            controls: Cell::default(),
            spent: Cell::default(),
            longest: Cell::default(),
            told: Cell::default(),
            left_out: Cell::default(),
        }
    }

    /// It knows how the window is: from here on its time goes by.
    fn start(&self) {
        self.began.set(Some(Instant::now()));
    }

    /// The time in the log, which stands still while paused.
    fn time(&self, now: Instant) -> u64 {
        let Some(began) = self.began.get() else {
            return 0;
        };
        let now = self.paused.get().unwrap_or(now);
        now.saturating_duration_since(began).as_millis() as u64
    }

    fn tell(&self, since: Instant, heard: Heard) {
        if self.paused.get().is_some() {
            return;
        }
        let at = self.time(since);
        if self.shared.any_late.load(Ordering::Relaxed)
            && let Some(of) = heard.of()
        {
            lock(&self.shared.late).remove(&of);
        }
        if let Err(TrySendError::Full((at, heard))) = self.tell.try_send((at, heard)) {
            match heard.of() {
                Some(of) => {
                    lock(&self.shared.late).insert(of, (at, heard));
                    self.shared.any_late.store(true, Ordering::Relaxed);
                },
                None => self.left_out.set(self.left_out.get() + 1),
            }
        }
        self.count(since);
    }

    /// Counts what one value, told since then, took of the main thread.
    fn count(&self, since: Instant) {
        let took = since.elapsed();
        self.told.set(self.told.get() + 1);
        self.spent.set(self.spent.get() + took);
        self.longest.set(self.longest.get().max(took));
    }

    /// Keeps the chats' data for the writer, telling it when it has none yet.
    fn chat(&self, since: Instant, value: Witnessed) {
        if self.paused.get().is_some() {
            return;
        }
        let waits = lock(&self.shared.chat)
            .replace((self.time(since), value))
            .is_some();
        if waits {
            return self.count(since);
        }
        self.tell(since, Heard::Chat);
    }

    fn pause(&self) {
        if self.paused.get().is_none() {
            self.paused.set(Some(Instant::now()));
        }
    }

    fn resume(&self) {
        if let Some(paused) = self.paused.take() {
            let began = self.began.get();
            self.began.set(began.map(|began| began + paused.elapsed()));
            if let Some(from) = self.controls.take() {
                self.tell(Instant::now(), Heard::Event(Event::Skip(from)));
            }
        }
    }

    /// The controls opened. The press that opened them is the last thing that
    /// was done for the recording's sake, if it is stopped there.
    fn opened_controls(&self) {
        self.controls.set(Some(self.pressed.get()));
    }

    /// Asks the writer to end the log; what to wait on, elsewhere.
    fn stop(&self, from_controls: bool) -> Stopping {
        let skip = self.controls.take().filter(|_| from_controls);
        let told = self.told.get();
        Stopping {
            tell: self.tell.clone(),
            shared: self.shared.clone(),
            at: self.time(Instant::now()),
            skip,
            cost: format!(
                "{told} values took the main thread {:.2} ms in all, {:.1} us each and {:.2} ms at most; {} left out",
                self.spent.get().as_secs_f64() * 1e3,
                self.spent.get().as_secs_f64() * 1e6 / told.max(1) as f64,
                self.longest.get().as_secs_f64() * 1e3,
                self.left_out.get(),
            ),
        }
    }
}

/// A recording that ends.
pub(super) struct Stopping {
    tell: SyncSender<(u64, Heard)>,
    shared: Arc<Shared>,
    at: u64,
    /// What happened since is not worth showing.
    skip: Option<u64>,
    cost: String,
}

impl Stopping {
    /// Until all of it is on the disk. Never call it on the main thread.
    pub(super) fn wait(self) -> Result<(), String> {
        let (done, wait) = mpsc::channel();
        let ended = self
            .skip
            .into_iter()
            .map(|from| Heard::Event(Event::Skip(from)))
            .chain([Heard::Stop(done)])
            .all(|heard| self.tell.send((self.at, heard)).is_ok());
        let written = ended && wait.recv_timeout(PATIENCE).is_ok();
        if !written {
            let problem = lock(&self.shared.problem).take();
            return Err(problem.unwrap_or_else(|| "the recording was not written out".to_owned()));
        }
        tracing::info!("recorded {:.1} s: {}", self.at as f64 / 1e3, self.cost);
        if super::drive::is_on() {
            eprintln!("recorded {:.1} s: {}", self.at as f64 / 1e3, self.cost);
        }
        Ok(())
    }
}

/// Tells what records now, if anything does.
fn tell(heard: impl FnOnce() -> Heard) {
    let since = Instant::now();
    if let Some(recorder) = recorder() {
        recorder.tell(since, heard());
    }
}

/// Tells of something in `window`, unless another one is recorded.
fn tell_of(window: &Window, heard: impl FnOnce() -> Heard) {
    let since = Instant::now();
    if let Some(recorder) = recorder().filter(|recorder| recorder.window == id(window)) {
        recorder.tell(since, heard());
    }
}

fn id(window: &Window) -> WindowId {
    window.window_handle().window_id()
}

struct Told;

impl Witness for Told {
    fn host(&self, key: &str, value: Witnessed) {
        match key {
            RECORDING => {},
            CHAT => {
                let since = Instant::now();
                if let Some(recorder) = recorder() {
                    recorder.chat(since, value);
                }
            },
            _ => tell(|| Heard::Host(key.to_owned(), value)),
        }
    }

    fn host_gone(&self, key: &str) {
        if key == RECORDING {
            return;
        }
        if let Some(recorder) = recorder().filter(|_| key == CHAT) {
            lock(&recorder.shared.chat).take();
        }
        tell(|| Heard::Event(Event::HostGone(key.to_owned())));
    }

    fn state(&self, module: &str, state: &Data) {
        tell(|| Heard::State(module.to_owned(), state.clone()));
    }

    fn look(&self, look: &WitnessedLook) {
        let Some((width, height)) = look.window.size else {
            return;
        };
        let look = Look {
            width,
            height,
            dark: look.dark,
            system_dark: look.system_dark,
            active: look.window.active,
            fullscreen: look.window.fullscreen,
            zoom: look.zoom,
        };
        tell(|| Heard::Event(Event::Look(look)));
    }
}

/// The app's files were read again: the user's own may have changed.
pub(crate) fn reloaded() {
    tell(|| Heard::Reloaded);
}

/// The words in a text field of `window` changed. Never call it for a secret
/// one, nor for one of a mod whose state is not kept (`Workspace::is_kept`).
pub(crate) fn field(window: &Window, key: &str, value: &str) {
    tell_of(window, || {
        Heard::Event(Event::Field(key.to_owned(), value.to_owned()))
    });
}

/// The words a text field of the recorded window holds, as a recording begins
/// or goes on. The same goes for it as for [`field`].
fn words_of(key: String, words: String) {
    tell(|| Heard::Event(Event::Field(key, words)));
}

pub(super) fn picture(picture: RgbaImage) {
    tell(|| Heard::Picture(picture));
}

fn button(button: MouseButton) -> Option<Button> {
    Some(match button {
        MouseButton::Left => Button::Left,
        MouseButton::Middle => Button::Middle,
        MouseButton::Right => Button::Right,
        MouseButton::Navigate(_) => return None,
    })
}

/// Hears the pointer over the whole of `window` before anything in it does,
/// if that is the one recorded.
pub(crate) fn listener(window: &Window) -> Option<impl IntoElement + use<>> {
    recorder().filter(|recorder| recorder.window == id(window))?;
    Some(canvas(|_, _, _| {}, hear).absolute().size_0())
}

fn hear<T>(_: T, (): (), window: &mut Window, _: &mut App) {
    window.on_mouse_event(|event: &MouseMoveEvent, phase, window, _| {
        if phase.capture() {
            let at = event.position;
            tell_of(window, || {
                Heard::Event(Event::Move(at.x.into(), at.y.into()))
            });
        }
    });
    window.on_mouse_event(|event: &MouseDownEvent, phase, window, _| {
        let Some(button) = button(event.button).filter(|_| phase.capture()) else {
            return;
        };
        if let Some(recorder) = recorder() {
            recorder.pressed.set(recorder.time(Instant::now()));
        }
        let (at, count) = (event.position, event.click_count as u32);
        tell_of(window, || {
            Heard::Event(Event::Down(at.x.into(), at.y.into(), button, count))
        });
    });
    window.on_mouse_event(|event: &MouseUpEvent, phase, window, _| {
        let Some(button) = button(event.button).filter(|_| phase.capture()) else {
            return;
        };
        let (at, count) = (event.position, event.click_count as u32);
        tell_of(window, || {
            Heard::Event(Event::Up(at.x.into(), at.y.into(), button, count))
        });
    });
    window.on_mouse_event(|event: &ScrollEvent, phase, window, _| {
        if !phase.capture() {
            return;
        }
        let (x, y, fine) = match event.delta {
            ScrollDelta::Pixels(by) => (by.x.into(), by.y.into(), true),
            ScrollDelta::Lines(by) => (by.x, by.y, false),
        };
        let at = event.position;
        tell_of(window, || {
            Heard::Event(Event::Wheel(at.x.into(), at.y.into(), x, y, fine))
        });
    });
}

/// Records `window` to `folder` from now on. The caller tells the window's
/// app to be witnessed by [`Told`] next.
fn begin(
    folder: PathBuf,
    take: Take,
    own: Option<PathBuf>,
    window: WindowId,
) -> Result<Rc<Recorder>, String> {
    let (tell, heard) = mpsc::sync_channel(WAITING);
    let shared = Arc::new(Shared::default());
    let recorder = Recorder::new(tell, shared.clone(), window);
    #[cfg(feature = "map")]
    crate::render::map::offline::see_anew();
    // The disk is only that thread's.
    std::thread::Builder::new()
        .name("replay-record".to_owned())
        .spawn(move || writing::run(folder, take, own, &shared, &heard))
        .map_err(|error| format!("cannot record: {error}"))?;
    let recorder = Rc::new(recorder);
    RECORDER.set(Some(recorder.clone()));
    Ok(recorder)
}

#[cfg(test)]
pub(super) fn begin_for_test(
    folder: &std::path::Path,
    take: Take,
    window: WindowId,
) -> Result<(), String> {
    begin(folder.to_owned(), take, None, window).map(|recorder| recorder.start())
}

#[cfg(test)]
pub(super) fn told() -> Box<dyn Witness> {
    Box::new(Told)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn field(key: &str, text: &str) -> Heard {
        Heard::Event(Event::Field(key.to_owned(), text.to_owned()))
    }

    fn fields(heard: Vec<(u64, Heard)>) -> Vec<(String, String)> {
        let field = |(_, heard)| match heard {
            Heard::Event(Event::Field(key, text)) => Some((key, text)),
            _ => None,
        };
        heard.into_iter().filter_map(field).collect()
    }

    fn recorder(room: usize) -> (Recorder, mpsc::Receiver<(u64, Heard)>) {
        let (tell, heard) = mpsc::sync_channel(room);
        let recorder = Recorder::new(tell, Arc::default(), WindowId::from(1));
        recorder.start();
        (recorder, heard)
    }

    #[test]
    fn how_the_window_is_as_it_begins_is_at_the_very_start() {
        let (tell, heard) = mpsc::sync_channel(8);
        let recorder = Recorder::new(tell, Arc::default(), WindowId::from(1));
        std::thread::sleep(Duration::from_millis(20));
        recorder.tell(Instant::now(), field("a", "1"));
        recorder.start();
        std::thread::sleep(Duration::from_millis(20));
        recorder.tell(Instant::now(), field("a", "2"));
        let times: Vec<_> = heard.try_iter().map(|(at, _)| at).collect();
        assert!(times[0] == 0 && times[1] >= 20, "{times:?}");
    }

    #[test]
    fn the_newest_value_there_was_no_room_for_waits() {
        let (recorder, heard) = recorder(1);
        let now = Instant::now();
        for (key, text) in [("a", "1"), ("a", "2"), ("b", "1"), ("b", "2")] {
            recorder.tell(now, field(key, text));
        }
        let all = |heard: &mpsc::Receiver<_>| fields(heard.try_iter().collect());
        assert_eq!(all(&heard), [("a".into(), "1".into())]);
        // A newer one that finds room takes the place of the one that waits.
        recorder.tell(now, field("a", "3"));
        assert_eq!(fields(recorder.shared.take_late()), [(
            "b".into(),
            "2".into()
        )]);
        assert_eq!(all(&heard), [("a".into(), "3".into())]);
        assert!(recorder.shared.take_late().is_empty());
        assert_eq!(recorder.left_out.get(), 0);
    }

    #[test]
    fn a_pause_is_no_part_of_the_time_and_nothing_is_heard_in_it() {
        let (recorder, heard) = recorder(8);
        recorder.pause();
        std::thread::sleep(Duration::from_millis(60));
        recorder.tell(Instant::now(), field("a", "1"));
        assert!(recorder.time(Instant::now()) < 40);
        recorder.resume();
        recorder.tell(Instant::now(), field("a", "2"));
        let heard: Vec<_> = heard.try_iter().collect();
        assert!(heard[0].0 < 40, "{}", heard[0].0);
        assert_eq!(fields(heard), [("a".into(), "2".into())]);
    }
}
