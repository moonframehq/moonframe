//! Playing a document: a thread mixes its sound into the clock's queue a
//! little ahead of the speakers, and one draws the frame at the clock's
//! time into `ui.video`'s ring each time the frame changes, paused or not
//! (a seek or an edit while paused draws once). The sound is the clock, so
//! the picture follows what is heard.

use {
    crate::{
        output::{self, Output},
        render::{Compositor, Mixer},
    },
    moonframe_edit::Document,
    moonframe_frames::{Format, Pattern, Writer},
    moonframe_media::{
        clock::Clock,
        picture::preview_size,
        stretch::{self, Stretch},
    },
    std::{
        sync::{
            Arc, Condvar, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        },
        thread,
        time::{Duration, SystemTime, UNIX_EPOCH},
    },
};

/// Sound mixed ahead of the speakers, seconds: what an edit or a seek
/// takes to be heard, at most.
const AHEAD: f64 = 0.12;
/// Frames mixed at a time.
const CHUNK: usize = 1024;
/// The preview's longer side, unless the app asks for another.
pub const PREVIEW: u32 = 1280;
/// Slots in the ring: one written, one read, one between.
const SLOTS: u32 = 3;

pub struct Shared {
    clock: Arc<Clock>,
    document: Mutex<Arc<Document>>,
    /// Bumped at each new document, for the picture to be drawn again.
    version: AtomicU64,
    stop: AtomicBool,
    looping: Mutex<Option<(f64, f64)>>,
    /// Playback speed (`f64` bits), clamped to `0.25..=4.0`.
    rate: AtomicU64,
    /// The preview's longer side, pixels.
    longest: AtomicU32,
    /// What ring names start with; the ring in use, named afresh each time
    /// it is replaced, so a view never takes a new ring for the old one.
    prefix: String,
    pub ring: Mutex<String>,
    /// Files changed on disk, each with its serial: readers of them go.
    forgotten: Mutex<Vec<(u64, String)>>,
    pub written: AtomicU64,
    pub skipped: AtomicU64,
    pub size: Mutex<(u32, u32)>,
    /// Bumped by anything that changes what is heard or seen (play,
    /// pause, seek, an edit, a loop, the preview's size, a file read
    /// afresh, stopping): the threads wait on it, rather than wake on a
    /// timer, while nothing moves.
    changes: Mutex<u64>,
    changed: Condvar,
    /// Told when the drawing thread puts the preview in a new ring or at a
    /// new size: what the engine publishes changed with no message.
    drawn: Mutex<Option<Box<dyn Fn() + Send>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn document(&self) -> Arc<Document> {
        lock(&self.document).clone()
    }

    /// The files forgotten after serial `seen`, and the newest serial.
    fn forgotten_since(&self, seen: u64) -> (Vec<String>, u64) {
        let forgotten = lock(&self.forgotten);
        let paths = forgotten
            .iter()
            .filter(|(serial, _)| *serial > seen)
            .map(|(_, path)| path.clone())
            .collect();
        (paths, forgotten.last().map_or(seen, |(serial, _)| *serial))
    }

    fn looping(&self) -> Option<(f64, f64)> {
        *lock(&self.looping)
    }

    fn rate(&self) -> f64 {
        stretch::clamp_rate(f64::from_bits(self.rate.load(Ordering::Acquire)))
    }

    /// Tells the threads something changed.
    fn wake(&self) {
        *lock(&self.changes) += 1;
        self.changed.notify_all();
    }

    /// How many changes there have been.
    fn change_count(&self) -> u64 {
        *lock(&self.changes)
    }

    /// Waits until there is a change after `seen`, or `most` passes (with
    /// none, until a change).
    fn wait(&self, seen: u64, most: Option<Duration>) {
        let changes = lock(&self.changes);
        let unchanged = |count: &mut u64| *count == seen;
        // A poisoned lock wakes the waiter too, which then looks again.
        match most {
            Some(most) => drop(self.changed.wait_timeout_while(changes, most, unchanged)),
            None => drop(self.changed.wait_while(changes, unchanged)),
        }
    }
}

pub struct Player {
    pub shared: Arc<Shared>,
    threads: Vec<thread::JoinHandle<()>>,
    _output: Output,
}

impl Player {
    /// A player with an empty document, paused at 0, drawing into rings
    /// named `ring-1`, `ring-2`, ...
    pub fn new(ring: &str) -> Self {
        let (clock, output) = output::open();
        let shared = Arc::new(Shared {
            clock,
            document: Mutex::new(Arc::new(Document::default())),
            version: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            looping: Mutex::new(None),
            rate: AtomicU64::new(1.0f64.to_bits()),
            longest: AtomicU32::new(PREVIEW),
            prefix: ring.to_owned(),
            ring: Mutex::new(String::new()),
            forgotten: Mutex::new(Vec::new()),
            written: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            size: Mutex::new((0, 0)),
            changes: Mutex::new(0),
            changed: Condvar::new(),
            drawn: Mutex::new(None),
        });
        let mut threads = Vec::new();
        for (name, work) in [("mix", mix as fn(&Shared)), ("draw", draw)] {
            let shared = shared.clone();
            match thread::Builder::new()
                .name(name.into())
                .spawn(move || work(&shared))
            {
                Ok(thread) => threads.push(thread),
                Err(error) => eprintln!("{name}: {error}"),
            }
        }
        Self {
            shared,
            threads,
            _output: output,
        }
    }

    /// Plays `document` from where the playhead is: an edit is heard and
    /// seen at once.
    pub fn set_document(&self, document: Document) {
        // A loop past the new edit's end is cut to it, or goes when the edit
        // ends before it starts: never plays silence past the edit.
        let end = document.duration();
        {
            let mut looping = lock(&self.shared.looping);
            *looping = looping
                .map(|(from, to)| (from, to.min(end)))
                .filter(|(from, to)| to > from);
        }
        *lock(&self.shared.document) = Arc::new(document);
        self.shared.version.fetch_add(1, Ordering::AcqRel);
        let at = self.position();
        self.shared.clock.jump(at);
        self.shared.wake();
    }

    pub fn document(&self) -> Arc<Document> {
        self.shared.document()
    }

    pub fn play(&self) {
        let end = self.document().duration();
        let at = self.position();
        match self.shared.looping() {
            Some((from, to)) if at < from || at >= to => self.seek(from),
            None if at >= end - 1e-3 => self.seek(0.),
            _ => {},
        }
        self.shared.clock.pause(false);
        self.shared.wake();
    }

    pub fn pause(&self) {
        self.shared.clock.pause(true);
        self.shared.wake();
    }

    pub fn playing(&self) -> bool {
        !self.shared.clock.is_paused()
    }

    pub fn seek(&self, at: f64) {
        let end = self.document().duration();
        self.shared.clock.jump(at.clamp(0., end.max(0.)));
        self.shared.wake();
    }

    pub fn position(&self) -> f64 {
        self.shared.clock.now()
    }

    /// Integer frame index at the current playhead.
    pub fn frame(&self) -> i64 {
        let document = self.document();
        frame_at(self.position(), document.fps, document.duration())
    }

    /// Pauses playback and steps by `delta` whole frames (`-1` or `+1`, etc.),
    /// clamped to `[0, last_frame]`.
    pub fn step(&self, delta: i64) {
        self.pause();
        let document = self.document();
        let fps = effective_fps(document.fps);
        let end = document.duration();
        if end <= 0. {
            return;
        }
        let current = frame_at(self.position(), fps, end);
        let target = current.saturating_add(delta).clamp(0, last_frame(fps, end));
        self.seek(target as f64 / fps);
    }

    pub fn set_rate(&self, rate: f64) {
        let clamped = stretch::clamp_rate(rate);
        let prev = self.rate();
        self.shared.rate.store(clamped.to_bits(), Ordering::Release);
        if (clamped - prev).abs() > 1e-6 {
            let at = self.position();
            self.shared.clock.jump(at);
            self.shared.wake();
        }
    }

    pub fn rate(&self) -> f64 {
        self.shared.rate()
    }

    /// Calls `then` each time the preview goes to a new ring or size, from
    /// the drawing thread.
    pub fn when_drawn(&self, then: impl Fn() + Send + 'static) {
        *lock(&self.shared.drawn) = Some(Box::new(then));
    }

    /// Plays `from .. to` over and over, cut to the edit's end; `None` plays
    /// on to the end.
    pub fn set_loop(&self, range: Option<(f64, f64)>) {
        // Never past the edit: the mixer plays to the loop's end, so silence
        // would fill the rest.
        let end = self.document().duration();
        let range = range
            .map(|(from, to)| (from, to.min(end)))
            .filter(|(from, to)| to > from && *from >= 0.);
        *lock(&self.shared.looping) = range;
        // Sound mixed past the loop's end, or wrapped at an old one, goes.
        let at = self.position();
        match range {
            Some((from, to)) if at < from || at >= to => self.seek(from),
            _ => self.seek(at),
        }
    }

    /// Reads `path` afresh: it changed on disk.
    pub fn forget(&self, path: &str) {
        let mut forgotten = lock(&self.shared.forgotten);
        let serial = forgotten.last().map_or(1, |(serial, _)| serial + 1);
        forgotten.push((serial, path.to_owned()));
        drop(forgotten);
        self.shared.version.fetch_add(1, Ordering::AcqRel);
        let at = self.position();
        self.shared.clock.jump(at);
        self.shared.wake();
    }

    /// The ring the preview is in now.
    pub fn ring(&self) -> String {
        lock(&self.shared.ring).clone()
    }

    pub fn looping(&self) -> Option<(f64, f64)> {
        self.shared.looping()
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared.clock.set_volume(volume);
    }

    pub fn volume(&self) -> f32 {
        self.shared.clock.volume()
    }

    /// The preview's longer side, pixels.
    pub fn set_preview(&self, longest: u32) {
        self.shared
            .longest
            .store(longest.clamp(16, 7680), Ordering::Release);
        self.shared.version.fetch_add(1, Ordering::AcqRel);
        self.shared.wake();
    }

    /// Stops at the end, unless looping. Called often.
    pub fn tick(&self) {
        if !self.playing() || self.looping().is_some() {
            return;
        }
        let end = self.document().duration();
        if self.position() >= end - 1e-3 {
            self.pause();
            self.shared.clock.jump(end);
            self.shared.wake();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.wake();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Keeps `AHEAD` seconds of sound queued from the playhead on.
fn mix(shared: &Shared) {
    let clock = &shared.clock;
    let rate = f64::from(clock.rate());
    let channels = usize::from(clock.channels());
    let mut mixer = Mixer::new(clock.rate(), clock.channels());
    let mut stretch = Stretch::new(clock.rate(), clock.channels());
    // The generation mixed for, the timeline time mixed up to, the timeline
    // time fed into `stretch`, and the speed mixed at.
    let mut place: Option<(u64, f64)> = None;
    let mut stretch_at: f64 = 0.;
    let mut stretch_speed: f64 = 1.;
    let mut version = u64::MAX;
    let mut forgotten = 0;
    while !shared.stop.load(Ordering::Acquire) {
        let mark = shared.change_count();
        let (generation, now) = clock.position();
        let speed = shared.rate();
        if place.is_none_or(|(of, _)| of != generation) || (speed - stretch_speed).abs() > 1e-6 {
            place = Some((generation, now));
            stretch.reset();
            stretch_at = now;
            stretch_speed = speed;
        }
        let seen = shared.version.load(Ordering::Acquire);
        if seen != version {
            version = seen;
            mixer.retry();
            let (paths, newest) = shared.forgotten_since(forgotten);
            forgotten = newest;
            for path in paths {
                mixer.forget(&path);
            }
        }
        if clock.queued() >= AHEAD {
            // Playing, the speakers take sound and room comes soon; paused,
            // none comes until something changes.
            idle(shared, mark, Duration::from_millis(4));
            continue;
        }
        let document = shared.document();
        let Some((_, mut cursor)) = place else {
            continue;
        };
        let looping = shared.looping();
        if let Some((from, to)) = looping
            && cursor >= to - 1e-9
        {
            cursor = from;
            stretch.reset();
            stretch_at = from;
        }
        let limit = looping.map_or_else(|| document.duration(), |(_, to)| to);
        if cursor >= limit - 1e-9 {
            idle(shared, mark, Duration::from_millis(4));
            continue;
        }
        if (speed - 1.0).abs() < 1e-6 {
            let frames = (((limit - cursor) * rate).ceil() as usize).clamp(1, CHUNK);
            let samples = mixer.mix(&document, cursor, frames);
            if clock.push(generation, cursor, &samples) {
                place = Some((generation, cursor + frames as f64 / rate));
            }
            continue;
        }
        let max_out = (((limit - cursor) / speed * rate).ceil() as usize).clamp(1, CHUNK);
        let samples = if stretch::audible_rate(speed) {
            while stretch.available() < max_out {
                let need = stretch.needed().max(CHUNK);
                let remaining = ((limit - stretch_at).max(0.) * rate).ceil() as usize;
                if remaining > 0 {
                    let read = need.min(remaining);
                    let raw = mixer.mix(&document, stretch_at, read);
                    stretch.push(&raw, speed);
                    stretch_at += read as f64 / rate;
                } else {
                    let pad = vec![0f32; need * channels];
                    stretch.push(&pad, speed);
                }
            }
            stretch.take(max_out)
        } else {
            vec![0f32; max_out * channels]
        };
        let span = (max_out as f64 / rate) * speed;
        if clock.push_at_speed(generation, cursor, speed, &samples) {
            place = Some((generation, cursor + span));
        }
    }
}

fn effective_fps(fps: f64) -> f64 {
    if fps > 0. {
        fps
    } else {
        25.
    }
}

fn last_frame(fps: f64, duration: f64) -> i64 {
    if duration <= 0. {
        return 0;
    }
    ((duration * effective_fps(fps)).ceil() as i64 - 1).max(0)
}

fn frame_at(now: f64, fps: f64, duration: f64) -> i64 {
    if duration <= 0. {
        return 0;
    }
    let fps = effective_fps(fps);
    let frame = (now.max(0.) * fps + 1e-6).floor() as i64;
    frame.clamp(0, last_frame(fps, duration))
}

/// Draws the frame at the playhead whenever it changes.
fn draw(shared: &Shared) {
    let mut compositor = Compositor::new(2, 2);
    let mut ring: Option<(Writer, usize)> = None;
    let mut rings = 0;
    // Whether the ring is new since a frame was last written to it.
    let mut renamed = false;
    let mut forgotten = 0;
    // What was drawn last: generation, version, frame and size.
    let mut drawn = (u64::MAX, u64::MAX, i64::MIN, (0, 0));
    while !shared.stop.load(Ordering::Acquire) {
        let mark = shared.change_count();
        let (generation, now) = shared.clock.position();
        let version = shared.version.load(Ordering::Acquire);
        let document = shared.document();
        let fps = effective_fps(document.fps);
        let end = document.duration();
        let frame = frame_at(now, fps, end);
        let longest = shared.longest.load(Ordering::Acquire);
        let size = preview_size(document.width, document.height, longest);
        let wanted = (generation, version, frame, size);
        if wanted == drawn {
            // Playing, the next frame is due within a frame's time; paused,
            // nothing is until something changes.
            let speed = shared.rate();
            idle(
                shared,
                mark,
                Duration::from_secs_f64((1. / (fps * speed)).clamp(0.002, 0.05)),
            );
            continue;
        }
        if (generation, version) == (drawn.0, drawn.1) && frame > drawn.2 + 1 {
            shared
                .skipped
                .fetch_add((frame - drawn.2 - 1) as u64, Ordering::Relaxed);
        }
        if version != drawn.1 {
            compositor.retry();
            let (paths, newest) = shared.forgotten_since(forgotten);
            forgotten = newest;
            for path in paths {
                compositor.forget(&path);
            }
        }
        drawn = wanted;
        let canvas = compositor.draw(&document, frame as f64 / fps, size.0, size.1);
        let bytes = canvas.pixels.len();
        if ring.as_ref().is_none_or(|(_, room)| *room < bytes) {
            // A new name: a view showing the old ring sees the change, as
            // a new ring under the old name could start at the frame
            // number it already showed.
            rings += 1;
            let name = format!("{}-{rings}", shared.prefix);
            match Writer::create(&name, SLOTS, bytes) {
                Ok(writer) => {
                    ring = Some((writer, bytes));
                    *lock(&shared.ring) = name;
                    renamed = true;
                },
                Err(error) => {
                    eprintln!("frame ring: {error}");
                    thread::sleep(Duration::from_millis(100));
                    continue;
                },
            }
        }
        if let Some((writer, _)) = &mut ring {
            match writer.write(
                canvas.width,
                canvas.height,
                Format::Rgba8,
                Pattern::Rggb,
                epoch_nanos(),
                &canvas.pixels,
            ) {
                Ok(_) => {
                    shared.written.fetch_add(1, Ordering::Relaxed);
                    let size = (canvas.width, canvas.height);
                    let resized = std::mem::replace(&mut *lock(&shared.size), size) != size;
                    if (resized || renamed)
                        && let Some(then) = &*lock(&shared.drawn)
                    {
                        then();
                    }
                    renamed = false;
                },
                Err(error) => eprintln!("frame ring: {error}"),
            }
        }
    }
}

/// Waits while nothing moves: while playing, `playing` at most (time moves
/// on its own); paused, until something changes.
fn idle(shared: &Shared, mark: u64, playing: Duration) {
    if shared.clock.is_paused() {
        shared.wait(mark, None);
    } else {
        shared.wait(mark, Some(playing));
    }
}

fn epoch_nanos() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64)
}
