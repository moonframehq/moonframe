//! The thread that writes a recording.

use {
    super::{CHAT, Heard, Of, Shared, lock},
    crate::replay::{LOG, SOURCES, texts::CUT},
    moonframe_replay::{Event, Take, Writer, diff, private_file, private_folder, said},
    serde_json::Value,
    std::{
        collections::HashMap,
        fs, io,
        path::{Path, PathBuf},
        sync::{
            atomic::Ordering,
            mpsc::{Receiver, TryRecvError},
        },
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
};

/// The most lost when the app is killed.
const FLUSH: Duration = Duration::from_secs(2);
/// How often the chats' data is read at most: it is large.
const READ: Duration = Duration::from_millis(100);
/// The largest file of the user's kept.
const SOURCE: u64 = 512 * 1024;

pub(super) fn run(
    folder: PathBuf,
    take: Take,
    own: Option<PathBuf>,
    shared: &Shared,
    heard: &Receiver<(u64, Heard)>,
) {
    let written = private_folder(&folder)
        .and_then(|()| Writer::create(&folder.join(LOG)))
        .and_then(|log| Writing::new(log, folder.clone(), own, take, shared).run(heard));
    if let Err(error) = written {
        let problem = format!("cannot record to {}: {error}", folder.display());
        tracing::warn!("{problem}");
        *lock(&shared.problem) = Some(problem);
    }
}

/// Something done at most once in a while, and never later than that after it
/// was asked for.
struct Every {
    period: Duration,
    last: Option<Instant>,
    asked: bool,
}

impl Every {
    fn new(period: Duration) -> Self {
        Self {
            period,
            last: None,
            asked: false,
        }
    }

    /// How long until it is to be done, if it was asked for.
    fn due(&self, now: Instant) -> Option<Duration> {
        let left = |last: Instant| (last + self.period).saturating_duration_since(now);
        self.asked.then(|| self.last.map_or(Duration::ZERO, left))
    }

    /// Whether to do it now, which it takes as done.
    fn take(&mut self, now: Instant) -> bool {
        let due = self.due(now) == Some(Duration::ZERO);
        if due {
            self.done(now);
        }
        due
    }

    fn done(&mut self, now: Instant) {
        (self.last, self.asked) = (Some(now), false);
    }
}

pub(super) struct Writing<'a> {
    log: Writer,
    /// The time of the last event written.
    last: u64,
    folder: PathBuf,
    /// The user's folder of this app, whose files the window is drawn from.
    own: Option<PathBuf>,
    take: Take,
    shared: &'a Shared,
    /// What the log told last of each value.
    values: HashMap<Of, Value>,
    sources: HashMap<String, String>,
    /// The chats' data with nothing new but more of an answer, not told yet.
    more: Option<(u64, Value)>,
    /// Where the pointer went since its place was last written.
    place: Option<(u64, f32, f32)>,
    placed: Option<u64>,
    /// Writes `place` once the pointer rests.
    rest: Every,
    flush: Every,
    read_chat: Every,
    tell_more: Every,
}

impl<'a> Writing<'a> {
    fn new(
        log: Writer,
        folder: PathBuf,
        own: Option<PathBuf>,
        take: Take,
        shared: &'a Shared,
    ) -> Self {
        Self {
            log,
            last: 0,
            folder,
            own,
            take,
            shared,
            values: HashMap::new(),
            sources: HashMap::new(),
            more: None,
            place: None,
            placed: None,
            rest: Every::new(take.moves_every()),
            flush: Every::new(FLUSH),
            read_chat: Every::new(READ.min(take.answers_every())),
            tell_more: Every::new(take.answers_every()),
        }
    }

    /// Writes an event down, never as before the one before it: a value may
    /// have waited, and a player reads on only while the times do.
    fn write(&mut self, at: u64, event: &Event) -> io::Result<()> {
        if let Some((moved, x, y)) = self.place.take() {
            self.write_as_it_is(moved, &Event::Move(x, y))?;
        }
        self.write_as_it_is(at, event)
    }

    fn write_as_it_is(&mut self, at: u64, event: &Event) -> io::Result<()> {
        self.last = self.last.max(at);
        self.flush.asked = true;
        self.log.write(self.last, event)
    }

    fn run(mut self, heard: &Receiver<(u64, Heard)>) -> io::Result<()> {
        let unix = SystemTime::now().duration_since(UNIX_EPOCH);
        let start = Event::Start {
            app: crate::app_id(),
            unix_ms: unix.unwrap_or_default().as_millis() as u64,
            take: self.take,
        };
        self.write(0, &start)?;
        self.sources(0)?;
        loop {
            let next = match heard.try_recv() {
                Err(TryRecvError::Empty) => {
                    // Caught up: now what found no room, and what is due.
                    self.hear_late()?;
                    self.due()?;
                    self.wait(heard)
                },
                Ok(next) => Some(next),
                Err(TryRecvError::Disconnected) => return self.log.finish(),
            };
            let Some((at, next)) = next else {
                continue;
            };
            if let Heard::Stop(done) = next {
                self.hear_late()?;
                self.chat_as_of(at)?;
                self.write(at, &Event::End)?;
                #[cfg(feature = "map")]
                crate::render::map::offline::save(&self.folder)?;
                self.log.finish()?;
                let _ = done.send(());
                return Ok(());
            }
            self.hear(at, next)?;
            self.due()?;
        }
    }

    /// The next thing heard; `None` once something else is due.
    fn wait(&self, heard: &Receiver<(u64, Heard)>) -> Option<(u64, Heard)> {
        let now = Instant::now();
        let every = [&self.flush, &self.read_chat, &self.rest, &self.tell_more];
        // One who left is found out the next time around.
        match every.iter().filter_map(|every| every.due(now)).min() {
            Some(due) => heard.recv_timeout(due).ok(),
            None => heard.recv().ok(),
        }
    }

    fn due(&mut self) -> io::Result<()> {
        let now = Instant::now();
        if self.read_chat.take(now) {
            self.read_chat()?;
        }
        if self.tell_more.take(now) {
            self.tell_more()?;
        }
        if self.rest.take(now)
            && let Some((at, x, y)) = self.place.take()
        {
            self.placed = Some(at);
            self.write_as_it_is(at, &Event::Move(x, y))?;
        }
        if self.flush.take(now) {
            self.log.flush()?;
            let size = fs::metadata(self.folder.join(LOG)).map_or(0, |file| file.len());
            self.shared.bytes.store(size, Ordering::Relaxed);
        }
        Ok(())
    }

    fn hear_late(&mut self) -> io::Result<()> {
        let late = self.shared.take_late();
        late.into_iter()
            .try_for_each(|(at, heard)| self.hear(at, heard))
    }

    fn hear(&mut self, at: u64, heard: Heard) -> io::Result<()> {
        match heard {
            Heard::Host(key, value) => {
                let value = moonframe_providers::to_json(&value);
                self.changed(at, Of::Host(key), value)
            },
            Heard::Chat => {
                self.read_chat.asked = true;
                Ok(())
            },
            Heard::State(key, state) => {
                let state = moonframe_providers::to_json(&state);
                self.changed(at, Of::State(key), state)
            },
            Heard::Event(Event::Move(x, y)) => self.moved(at, x, y),
            Heard::Event(event) => {
                match &event {
                    Event::HostGone(key) => {
                        if key == CHAT {
                            self.more = None;
                            self.tell_more.asked = false;
                            // One that came after is in the slot, and says so.
                            self.read_chat.asked = lock(&self.shared.chat).is_some();
                        }
                        self.values.remove(&Of::Host(key.clone()));
                    },
                    // What was pressed is what showed.
                    Event::Down(..) => self.chat_as_of(at)?,
                    _ => {},
                }
                self.write(at, &event)
            },
            Heard::Picture(picture) => {
                // Exactly what the window had then.
                self.chat_as_of(at)?;
                let name = format!("{at}.png");
                let file = private_file(&self.folder.join(&name))?;
                let mut file = io::BufWriter::new(file);
                picture
                    .write_to(&mut file, image::ImageFormat::Png)
                    .map_err(io::Error::other)?;
                self.write(at, &Event::Picture(name))
            },
            Heard::Reloaded => self.sources(at),
            Heard::Stop(_) => Ok(()),
        }
    }

    /// Keeps where the pointer is as often as the recording asks, and where it
    /// came to rest, or was when anything else happened, always.
    fn moved(&mut self, at: u64, x: f32, y: f32) -> io::Result<()> {
        let every = self.take.moves_every().as_millis() as u64;
        if self.placed.is_some_and(|placed| at < placed + every) {
            self.place = Some((at, x, y));
            self.rest.asked = true;
            return Ok(());
        }
        self.placed = Some(at);
        self.place = None;
        self.rest.done(Instant::now());
        self.write_as_it_is(at, &Event::Move(x, y))
    }

    /// Reads the newest of the chats' data and writes it down, unless it is
    /// only more of an answer: that waits for its turn.
    fn read_chat(&mut self) -> io::Result<()> {
        let Some((at, value)) = lock(&self.shared.chat).take() else {
            return Ok(());
        };
        let mut value = moonframe_providers::to_json(&value);
        if self.take == Take::Day {
            said::take_out(&mut value, CUT);
            let told = self.values.get(&Of::Host(CHAT.to_owned()));
            if told.is_some_and(|told| said::only_more(told, &value)) {
                self.more = Some((at, value));
                self.tell_more.asked = true;
                return Ok(());
            }
        }
        self.more = None;
        self.tell_more.done(Instant::now());
        self.changed(at, Of::Host(CHAT.to_owned()), value)
    }

    fn tell_more(&mut self) -> io::Result<()> {
        let Some((at, value)) = self.more.take() else {
            return Ok(());
        };
        self.changed(at, Of::Host(CHAT.to_owned()), value)
    }

    /// Writes down all of the chats' data there is.
    fn chat_as_of(&mut self, at: u64) -> io::Result<()> {
        self.read_chat.asked = false;
        self.read_chat()?;
        self.tell_more.asked = false;
        self.more = self.more.take().map(|(_, value)| (at, value));
        self.tell_more()
    }

    fn changed(&mut self, at: u64, of: Of, value: Value) -> io::Result<()> {
        let old = self.values.entry(of.clone()).or_default();
        let Some(patch) = diff(old, &value) else {
            return Ok(());
        };
        *old = value;
        let event = match of {
            Of::Host(key) => Event::Host(key, patch),
            Of::State(key) => Event::State(key, patch),
            Of::Field(_) | Of::Look | Of::Move | Of::Sources => return Ok(()),
        };
        self.write(at, &event)
    }

    /// The user's own files the window is drawn from: their mods, which
    /// agents write, their components, shell and style.
    fn sources(&mut self, at: u64) -> io::Result<()> {
        let Some(own) = &self.own else {
            return Ok(());
        };
        let mut found = HashMap::new();
        for source in SOURCES {
            read(own, &own.join(source), &mut found);
        }
        let changed = (found.iter())
            .filter(|(name, text)| self.sources.get(*name) != Some(text))
            .map(|(name, text)| Event::Source(name.clone(), Some(text.clone())));
        let gone = (self.sources.keys())
            .filter(|name| !found.contains_key(*name))
            .map(|name| Event::Source(name.clone(), None));
        let events: Vec<_> = changed.chain(gone).collect();
        self.sources = found;
        events.iter().try_for_each(|event| self.write(at, event))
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json};

    /// The log of what `f` has written, for a recording of kind `take`.
    fn log(take: Take, f: impl FnOnce(&mut Writing<'_>)) -> Vec<(u64, Event)> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(LOG);
        let (log, shared) = (Writer::create(&path).unwrap(), Shared::default());
        let mut writing = Writing::new(log, folder.path().to_owned(), None, take, &shared);
        f(&mut writing);
        writing.log.finish().unwrap();
        let mut reader = moonframe_replay::Reader::open(&path).unwrap();
        std::iter::from_fn(|| reader.next_event().unwrap())
            .map(|(at, event, _)| (at, event))
            .collect()
    }

    #[test]
    fn times_never_go_back() {
        let events = log(Take::Day, |writing| {
            writing.write(20, &Event::HostGone("a".to_owned())).unwrap();
            writing.write(10, &Event::End).unwrap();
        });
        assert_eq!(events, [
            (20, Event::HostGone("a".to_owned())),
            (20, Event::End)
        ]);
    }

    #[test]
    fn the_pointer_is_kept_less_often_but_always_where_something_happened() {
        let moves = |writing: &mut Writing<'_>| {
            for at in 0..10 {
                let moved = Event::Move(at as f32, 0.);
                writing.hear(at * 10, Heard::Event(moved)).unwrap();
            }
            writing.write(95, &Event::End).unwrap();
        };
        let day = log(Take::Day, moves);
        let at: Vec<u64> = day.iter().map(|(at, _)| *at).collect();
        assert_eq!(at, [0, 50, 90, 95]);
        assert_eq!(log(Take::Clip, moves).len(), 11);
    }

    #[test]
    fn chats_that_are_gone_do_not_come_back() {
        let chat = Of::Host(CHAT.to_owned());
        let events = log(Take::Day, |writing| {
            writing.changed(1, chat.clone(), json!({ "n": 1 })).unwrap();
            writing.more = Some((2, json!({ "n": 2 })));
            writing.tell_more.asked = true;
            let gone = Event::HostGone(CHAT.to_owned());
            writing.hear(3, Heard::Event(gone)).unwrap();
            writing.due().unwrap();
            writing.chat_as_of(4).unwrap();
        });
        assert_eq!(events.last(), Some(&(3, Event::HostGone(CHAT.to_owned()))));
    }

    #[test]
    fn something_is_done_once_in_a_while_and_only_when_asked() {
        let mut every = Every::new(Duration::from_secs(1));
        let now = Instant::now();
        assert!(!every.take(now));
        every.asked = true;
        assert!(every.take(Instant::now()));
        let now = every.last.unwrap();
        every.asked = true;
        assert!(!every.take(now + Duration::from_millis(900)));
        assert!(every.take(now + Duration::from_secs(1)));
        assert_eq!(every.due(now), None);
    }
}
