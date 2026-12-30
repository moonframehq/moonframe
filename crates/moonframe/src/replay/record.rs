//! Recording: the main thread only hands values on, and a thread of its own
//! finds what changed, writes it down and packs it. When that thread falls
//! behind, a value is left out and the next one of the same key makes up
//! for it.

use {
    super::{LOG, drive, texts::CUT},
    crate::app::MoonframeApp,
    gpui_kit::{
        App, Entity, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
        ScrollDelta, ScrollEvent, Styled as _, Window, canvas,
    },
    image::RgbaImage,
    moonframe_core::{Data, Witness, Witnessed, WitnessedLook},
    moonframe_replay::{Button, Event, Look, Writer, diff, said},
    serde_json::Value,
    std::{
        collections::HashMap,
        fs, io,
        path::{Path, PathBuf},
        sync::{
            OnceLock,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
        },
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
};

/// Values waiting to be written, before they are left out.
const WAITING: usize = 4096;
/// The pointer's place is kept this often as it moves.
const MOVES: Duration = Duration::from_millis(50);
/// How often answers coming in are looked at.
const STREAMING: Duration = Duration::from_secs(1);
/// The most lost when the app is killed.
const FLUSH: Duration = Duration::from_secs(2);
/// The largest file of the user's kept.
const SOURCE: u64 = 512 * 1024;

static RECORDER: OnceLock<Recorder> = OnceLock::new();

enum Heard {
    Host(String, Witnessed),
    State(String, Data),
    Event(Event),
    Picture(RgbaImage),
    Reloaded,
    Stop(mpsc::Sender<()>),
}

struct Recorder {
    tell: SyncSender<(u64, Heard)>,
    began: Instant,
    /// What it cost the main thread, in nanoseconds, and how many values it
    /// was told.
    spent: AtomicU64,
    told: AtomicU64,
    left_out: AtomicU64,
    /// When the pointer's place was last kept.
    moved: AtomicU64,
}

impl Recorder {
    fn tell(&self, since: Instant, heard: Heard) {
        let at = since.duration_since(self.began).as_millis() as u64;
        if let Err(TrySendError::Full(_)) = self.tell.try_send((at, heard)) {
            self.left_out.fetch_add(1, Ordering::Relaxed);
        }
        self.told.fetch_add(1, Ordering::Relaxed);
        let took = since.elapsed().as_nanos() as u64;
        self.spent.fetch_add(took, Ordering::Relaxed);
    }
}

fn tell(heard: impl FnOnce() -> Heard) {
    if let Some(recorder) = RECORDER.get() {
        let since = Instant::now();
        recorder.tell(since, heard());
    }
}

struct Told;

impl Witness for Told {
    fn host(&self, key: &str, value: Witnessed) {
        tell(|| Heard::Host(key.to_owned(), value));
    }

    fn host_gone(&self, key: &str) {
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

/// The words in a text field changed. Never call it for a secret one.
pub(crate) fn field(key: &str, value: &str) {
    tell(|| Heard::Event(Event::Field(key.to_owned(), value.to_owned())));
}

pub(super) fn picture(picture: RgbaImage) {
    tell(|| Heard::Picture(picture));
}

/// Begins, where the environment asks for it.
pub(crate) fn start(
    app: &Entity<MoonframeApp>,
    own: Option<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(folder) = std::env::var_os("MOONFRAME_RECORD").map(PathBuf::from) else {
        return;
    };
    let log = fs::create_dir_all(&folder).and_then(|()| Writer::create(&folder.join(LOG)));
    let log = match log {
        Ok(log) if folder.is_absolute() => log,
        Ok(_) => return eprintln!("MOONFRAME_RECORD: not an absolute path"),
        Err(error) => return eprintln!("cannot record to {}: {error}", folder.display()),
    };
    let (tell, heard) = mpsc::sync_channel(WAITING);
    let began = Instant::now();
    let recorder = Recorder {
        tell,
        began,
        spent: AtomicU64::new(0),
        told: AtomicU64::new(0),
        left_out: AtomicU64::new(0),
        moved: AtomicU64::new(0),
    };
    if RECORDER.set(recorder).is_err() {
        return;
    }
    let writing = Writing {
        log,
        folder,
        own,
        values: HashMap::new(),
        sources: HashMap::new(),
        chat: None,
        chat_at: began,
    };
    let started = std::thread::Builder::new()
        .name("replay-record".to_owned())
        .spawn(move || {
            if let Err(error) = writing.run(&heard) {
                eprintln!("the recording stopped: {error}");
            }
        });
    if let Err(error) = started {
        return eprintln!("cannot record: {error}");
    }
    app.update(cx, |app, _| app.workspace.witness(Box::new(Told)));
    cx.on_app_quit(|_| {
        stop();
        std::future::ready(())
    })
    .detach();
    drive::start(window, cx);
}

/// Writes down all so far, and says what it cost.
pub(super) fn stop() {
    let Some(recorder) = RECORDER.get() else {
        return;
    };
    let (done, wait) = mpsc::channel();
    let at = recorder.began.elapsed().as_millis() as u64;
    if recorder.tell.send((at, Heard::Stop(done))).is_err() {
        return;
    }
    let _ = wait.recv_timeout(Duration::from_secs(5));
    let get = |count: &AtomicU64| count.load(Ordering::Relaxed);
    let (told, spent) = (get(&recorder.told), get(&recorder.spent));
    eprintln!(
        "recorded {:.1} s: {told} values took the main thread {:.2} ms in all, {:.1} us each; {} left out",
        at as f64 / 1000.,
        spent as f64 / 1e6,
        spent as f64 / 1e3 / told.max(1) as f64,
        get(&recorder.left_out),
    );
}

fn button(button: MouseButton) -> Option<Button> {
    Some(match button {
        MouseButton::Left => Button::Left,
        MouseButton::Middle => Button::Middle,
        MouseButton::Right => Button::Right,
        MouseButton::Navigate(_) => return None,
    })
}

/// Hears the pointer over the whole window before anything in it does.
pub(crate) fn listener() -> Option<impl IntoElement> {
    let recorder = RECORDER.get()?;
    let hear = move |_, (), window: &mut Window, _: &mut App| {
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, _| {
            if !phase.capture() {
                return;
            }
            let since = Instant::now();
            let now = since.duration_since(recorder.began).as_millis() as u64;
            let last = recorder.moved.load(Ordering::Relaxed);
            if now < last + MOVES.as_millis() as u64 {
                return;
            }
            recorder.moved.store(now, Ordering::Relaxed);
            let at = event.position;
            recorder.tell(since, Heard::Event(Event::Move(at.x.into(), at.y.into())));
        });
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
            if let Some(button) = button(event.button).filter(|_| phase.capture()) {
                let (at, count) = (event.position, event.click_count as u32);
                tell(|| Heard::Event(Event::Down(at.x.into(), at.y.into(), button, count)));
            }
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
            if let Some(button) = button(event.button).filter(|_| phase.capture()) {
                let (at, count) = (event.position, event.click_count as u32);
                tell(|| Heard::Event(Event::Up(at.x.into(), at.y.into(), button, count)));
            }
        });
        window.on_mouse_event(move |event: &ScrollEvent, phase, _, _| {
            if !phase.capture() {
                return;
            }
            let (x, y, fine) = match event.delta {
                ScrollDelta::Pixels(by) => (by.x.into(), by.y.into(), true),
                ScrollDelta::Lines(by) => (by.x, by.y, false),
            };
            let at = event.position;
            tell(|| Heard::Event(Event::Wheel(at.x.into(), at.y.into(), x, y, fine)));
        });
    };
    Some(canvas(|_, _, _| {}, hear).absolute().size_0())
}

/// The thread that writes.
struct Writing {
    log: Writer,
    folder: PathBuf,
    /// The user's folder of this app, whose files the window is drawn from.
    own: Option<PathBuf>,
    /// What the log told last of each value: the host's under `h`, a mod's
    /// state under `s`.
    values: HashMap<(char, String), Value>,
    sources: HashMap<String, String>,
    /// The chats' data with nothing new but more of an answer, not told yet.
    chat: Option<(u64, Value)>,
    chat_at: Instant,
}

impl Writing {
    fn run(mut self, heard: &Receiver<(u64, Heard)>) -> io::Result<()> {
        let unix = SystemTime::now().duration_since(UNIX_EPOCH);
        let start = Event::Start {
            app: crate::app_id(),
            unix_ms: unix.unwrap_or_default().as_millis() as u64,
        };
        self.log.write(0, &start)?;
        self.sources(0)?;
        let mut flushed = Instant::now();
        loop {
            match heard.recv_timeout(STREAMING / 4) {
                Ok((at, Heard::Stop(done))) => {
                    self.tell_chat(at)?;
                    self.log.finish()?;
                    let _ = done.send(());
                    return Ok(());
                },
                Ok((at, heard)) => self.hear(at, heard)?,
                Err(RecvTimeoutError::Timeout) => {},
                Err(RecvTimeoutError::Disconnected) => return self.log.finish(),
            }
            if self.chat_at.elapsed() >= STREAMING
                && let Some((at, _)) = &self.chat
            {
                self.tell_chat(*at)?;
            }
            if flushed.elapsed() >= FLUSH {
                flushed = Instant::now();
                self.log.flush()?;
            }
        }
    }

    fn hear(&mut self, at: u64, heard: Heard) -> io::Result<()> {
        match heard {
            Heard::Host(key, value) => {
                let mut value = moonframe_providers::to_json(&value);
                if key != "chat" {
                    return self.changed(at, 'h', key, value);
                }
                said::take_out(&mut value, CUT);
                let told = self.values.get(&('h', key));
                let only_more = told.is_some_and(|told| still(told) == still(&value));
                self.chat = Some((at, value));
                if !only_more {
                    self.tell_chat(at)?;
                }
                Ok(())
            },
            Heard::State(key, state) => {
                self.changed(at, 's', key, moonframe_providers::to_json(&state))
            },
            Heard::Event(event) => {
                if let Event::HostGone(key) = &event {
                    self.values.remove(&('h', key.clone()));
                }
                self.log.write(at, &event)
            },
            Heard::Picture(picture) => {
                // Exactly what the window had then.
                self.tell_chat(at)?;
                let name = format!("{at}.png");
                let saved = picture.save(self.folder.join(&name));
                saved.map_err(io::Error::other)?;
                self.log.write(at, &Event::Picture(name))
            },
            Heard::Reloaded => self.sources(at),
            Heard::Stop(_) => Ok(()),
        }
    }

    fn tell_chat(&mut self, at: u64) -> io::Result<()> {
        let Some((_, value)) = self.chat.take() else {
            return Ok(());
        };
        self.chat_at = Instant::now();
        self.changed(at, 'h', "chat".to_owned(), value)
    }

    fn changed(&mut self, at: u64, kind: char, key: String, value: Value) -> io::Result<()> {
        let old = self.values.entry((kind, key.clone())).or_default();
        let Some(patch) = diff(old, &value) else {
            return Ok(());
        };
        *old = value;
        let event = match kind {
            'h' => Event::Host(key, patch),
            _ => Event::State(key, patch),
        };
        self.log.write(at, &event)
    }

    /// The user's own files the window is drawn from: their mods, which
    /// agents write, and their style.
    fn sources(&mut self, at: u64) -> io::Result<()> {
        let Some(own) = &self.own else {
            return Ok(());
        };
        let mut found = HashMap::new();
        read(own, &own.join("style.luau"), &mut found);
        read(own, &own.join("mods"), &mut found);
        for (name, text) in &found {
            if self.sources.get(name) != Some(text) {
                let event = Event::Source(name.clone(), Some(text.clone()));
                self.log.write(at, &event)?;
            }
        }
        for name in self.sources.keys() {
            if !found.contains_key(name) {
                self.log.write(at, &Event::Source(name.clone(), None))?;
            }
        }
        self.sources = found;
        Ok(())
    }
}

/// Reads the text files at `path` into `found`, by their path in `own`.
fn read(own: &Path, path: &Path, found: &mut HashMap<String, String>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            if !entry.file_name().to_string_lossy().starts_with('.') {
                read(own, &entry.path(), found);
            }
        }
        return;
    }
    let small = fs::metadata(path).is_ok_and(|file| file.len() <= SOURCE);
    if let (true, Ok(name)) = (small, path.strip_prefix(own))
        && let Ok(text) = fs::read_to_string(path)
    {
        found.insert(name.to_string_lossy().into_owned(), text);
    }
}

/// The chats' data without how much of each message shows.
fn still(chats: &Value) -> Value {
    let mut chats = chats.clone();
    let rows = chats
        .get_mut("chats")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(|chat| chat.pointer_mut("/view/rows")?.as_array_mut())
        .flatten();
    for row in rows {
        if let Some(said) = row.pointer_mut("/text/said") {
            said.take();
        }
    }
    chats
}
