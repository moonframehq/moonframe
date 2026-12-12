//! Matinee's engine: plays a file into `ui.video`'s ring (`matinee`) and
//! its sound to the speakers. A process provider: commands come on stdin
//! as `{"message": ...}` lines, and its state goes out on stdout as one
//! JSON object per line, which the app reads as `app.engine`.
//!
//! Commands: `{"open": PATH, "start": SECONDS?}` (without `start`, where
//! it was left), `"play"`, `"pause"`, `"toggle"`, `{"seek": SECONDS}`,
//! `{"preview": WHOLE_SECONDS}` (false to cancel),
//! `{"skip": SECONDS}`, `{"volume": 0-1}`, `{"nudge": -1-1}` (the volume, by
//! that much), `"mute"`, `{"audio": INDEX}`,
//! `{"subtitles": INDEX}` (-1 for none), `"stop"`, and
//! `{"play": {"server", "item", "start", "title"}}` for a Jellyfin item,
//! whose progress goes back to the server. `{"prepare": {...}}` opens one
//! ahead, paused at its start and unreported, while its page shows: a
//! `play` of the same item then starts at once; `{"prepare_next":
//! {"server", "series"}}` does it for a show's next episode.
//!
//! `MATINEE_OPEN=PATH` (with `MATINEE_START=SECONDS` and
//! `MATINEE_VOLUME=0-1`) opens a file as it starts, for tests and demos;
//! `MATINEE_PLAY='{"server": ..., "item": ...}'` plays a server's item.
//!
//! It also plays a file on its own, for testing without the app:
//! `matinee-engine PATH [--for SECONDS] [--volume 0-1]` prints its state
//! each second.

// keep-sorted start
mod clock;
mod decode;
mod input;
mod jellyfin;
mod output;
mod player;
mod preferences;
mod preview;
mod queue;
mod resume;
mod sidecar;
mod subtitles;
mod tempo;
mod tracks;
mod video;
// keep-sorted end

use {
    player::{Player, lock},
    resume::Places,
    serde_json::{Value, json},
    std::{
        io::{BufRead, Write},
        sync::{
            atomic::Ordering,
            mpsc::{self, RecvTimeoutError},
        },
        thread,
        time::{Duration, Instant},
    },
    tracks::Choice,
};

/// How often state goes out while playing.
const TICK: Duration = Duration::from_millis(250);
/// How often the place in a playing file is saved.
const SAVE: Duration = Duration::from_secs(10);

enum Event {
    Command(Value),
    Preview,
    Quit,
}

struct Engine {
    queue: queue::Queue,
    prefs: preferences::Preferences,
    player: Option<Player>,
    error: Option<String>,
    volume: f32,
    muted: bool,
    places: Places,
    /// Where the open file resumed, to offer starting over.
    resumed: Option<f64>,
    saved: Instant,
    /// A server item playing, which hears how it goes.
    remote: Option<jellyfin::Session>,
    /// What to call what plays, when its address is no name.
    title: Option<String>,
    /// The server item opened ahead and not played yet.
    prepared: Option<String>,
}

impl Engine {
    fn new() -> Self {
        Self {
            queue: queue::Queue::default(),
            prefs: preferences::Preferences::load(),
            player: None,
            error: None,
            volume: 1.,
            muted: false,
            places: Places::load(),
            resumed: None,
            saved: Instant::now(),
            remote: None,
            title: None,
            prepared: None,
        }
    }

    fn obey(&mut self, message: &Value, events: &mpsc::Sender<Event>) {
        let number = |key: &str| message.get(key).and_then(Value::as_f64);
        let index = |key: &str| number(key).map(|value| (value >= 0.).then_some(value as usize));
        match message {
            Value::String(word) => match word.as_str() {
                "play" => self.pause(false),
                "pause" => self.pause(true),
                "toggle" => {
                    let paused = self.player.as_ref().is_some_and(|player| {
                        player.shared.clock.is_paused()
                            || player.shared.ended.load(Ordering::Acquire)
                    });
                    self.pause(!paused);
                },
                "mute" => {
                    self.muted = !self.muted;
                    self.apply_volume();
                },
                "next" => self.advance(),
                "cancel-next" => self.queue.cancel(),
                "previous-chapter" | "next-chapter" => {
                    if let Some(player) = &self.player
                        && let Some(chapters) = player.info["chapters"].as_array()
                    {
                        let position = player.position();
                        let starts = chapters.iter().filter_map(|c| c["start"].as_f64());
                        if word == "previous-chapter" {
                            player.seek(starts.rev().find(|s| *s < position - 2.).unwrap_or(0.));
                        } else if let Some(start) = starts.into_iter().find(|s| *s > position + 0.1)
                        {
                            player.seek(start);
                        }
                    }
                },
                "stop" => {
                    self.queue = queue::Queue::default();
                    self.remember();
                    self.end_remote();
                    self.player = None;
                    self.error = None;
                    self.prepared = None;
                },
                _ => eprintln!("unknown command {word}"),
            },
            Value::Object(fields) => {
                if let Some(path) = fields.get("open").and_then(Value::as_str) {
                    self.end_remote();
                    self.queue = queue::Queue::local(&message["paths"]);
                    self.title = None;
                    self.prepared = None;
                    self.open(path, None, number("start"), None, true);
                } else if let Some(play) = fields.get("play") {
                    self.play(play, false);
                } else if let Some(play) = fields.get("prepare") {
                    self.play(play, true);
                } else if let Some(show) = fields.get("prepare_next") {
                    self.prepare_next(show);
                } else if let Some(change) = fields.get("preferences") {
                    self.prefs.update(change);
                    self.prefs.save();
                    if change.get("speed").is_some() {
                        self.switch(|_| {});
                    }
                    if let Some(player) = &self.player {
                        player.shared.adjust(&self.prefs);
                    }
                } else if fields.contains_key("preview") {
                    if let Some(player) = &mut self.player {
                        let at = number("preview").filter(|at| *at >= 0. && *at < player.duration);
                        player.previews.request(
                            at.map(|at| at as u64),
                            &player.file,
                            player.headers.as_deref(),
                            &player.shared,
                            events,
                        );
                    }
                } else if let Some(at) = number("seek") {
                    if let Some(player) = &self.player {
                        player.seek(at);
                    }
                } else if let Some(by) = number("skip") {
                    if let Some(player) = &self.player {
                        player.seek(player.position() + by);
                    }
                } else if let Some(volume) = number("volume")
                    .or_else(|| number("nudge").map(|by| f64::from(self.volume) + by))
                {
                    self.volume = volume.clamp(0., 1.) as f32;
                    self.muted = false;
                    self.apply_volume();
                } else if let Some(audio) = index("audio") {
                    self.switch(|choice| choice.audio = audio);
                } else if let Some(subtitles) = index("subtitles") {
                    self.switch(|choice| {
                        choice.subtitles = subtitles;
                        choice.external = None;
                    });
                } else if let Some(path) = fields.get("external").and_then(Value::as_str) {
                    self.switch(|choice| {
                        choice.subtitles = None;
                        choice.external = Some(path.into());
                    });
                }
            },
            _ => {},
        }
    }

    fn advance(&mut self) {
        if let Some(next) = self.queue.pop() {
            if let Some(path) = next["open"].as_str() {
                self.open(path, None, None, None, true);
            } else {
                self.play(&next, false);
            }
        }
    }

    fn apply_volume(&self) {
        if let Some(player) = &self.player {
            let volume = if self.muted {
                0.
            } else {
                self.volume
            };
            player.shared.clock.set_volume(volume);
        }
    }

    /// Opens `path` at `start`, or where it was left, playing once its
    /// first frame shows if `autoplay`, else paused there.
    fn open(
        &mut self,
        path: &str,
        headers: Option<&str>,
        start: Option<f64>,
        choice: Option<Choice>,
        autoplay: bool,
    ) {
        self.remember();
        // The old player lets go of the ring first.
        self.player = None;
        let resumed = if start.is_none() {
            self.places.start(path)
        } else {
            None
        };
        if choice.is_none() {
            self.prefs.delay = 0.;
            self.prefs.audio_delay = 0.;
        }
        match Player::open(
            path,
            headers,
            start.or(resumed).unwrap_or(0.),
            choice,
            autoplay,
            &self.prefs,
        ) {
            Ok(player) => {
                self.player = Some(player);
                self.apply_volume();
                self.error = None;
                self.resumed = resumed;
            },
            Err(error) => self.error = Some(error),
        }
    }

    /// Plays a Jellyfin item, `{ server, item, start, title }`, or with
    /// `prepare` opens it ahead, paused and unreported.
    fn play(&mut self, play: &Value, prepare: bool) {
        let text = |key: &str| play.get(key).and_then(Value::as_str).unwrap_or_default();
        let start = play.get("start").and_then(Value::as_f64).unwrap_or(0.);
        if self.prepared.as_deref() == Some(text("item"))
            && let Some(player) = &self.player
        {
            if !prepare {
                self.queue = queue::Queue::remote(play.clone());
                // Opened ahead: start it, from elsewhere if asked to.
                self.prepared = None;
                if (player.position() - start).abs() > 2. {
                    player.seek(start);
                    self.resumed = (start > 0.).then_some(start);
                }
                if player.shared.written.load(Ordering::Acquire) > 0 {
                    player.shared.clock.pause(false);
                } else {
                    player.shared.autoplay.store(true, Ordering::Release);
                }
            }
            return;
        }
        // Something playing is never replaced by a page opened ahead.
        if prepare
            && self.prepared.is_none()
            && self
                .player
                .as_ref()
                .is_some_and(|player| !player.shared.clock.is_paused())
        {
            return;
        }
        self.end_remote();
        // A new server selection supersedes any local queue even if opening fails.
        self.queue = queue::Queue::default();
        match jellyfin::Session::open(text("server"), text("item")) {
            Ok((url, headers, session)) => {
                self.open(&url, Some(&headers), Some(start), None, !prepare);
                self.title = Some(text("title").to_owned()).filter(|title| !title.is_empty());
                // The server's resume point is where it starts: offer to
                // start over, as for a file.
                self.resumed = (start > 0.).then_some(start);
                if self.player.is_some() {
                    if !prepare {
                        self.queue = queue::Queue::remote(play.clone());
                    }
                    self.remote = Some(session);
                }
                self.prepared = prepare.then(|| text("item").to_owned());
            },
            Err(error) => {
                self.player = None;
                self.error = Some(error);
            },
        }
    }

    /// Opens ahead the episode of a show to watch next,
    /// `{ server, series }`: what its page's Play starts.
    fn prepare_next(&mut self, show: &Value) {
        let text = |key: &str| show.get(key).and_then(Value::as_str).unwrap_or_default();
        match jellyfin::next_episode(text("server"), text("series")) {
            Ok(Some(play)) => self.play(&play, true),
            Ok(None) => {},
            Err(error) => eprintln!("next episode: {error}"),
        }
    }

    /// Tells the server what played stopped where it is.
    fn end_remote(&mut self) {
        if let Some(remote) = self.remote.take() {
            let position = self.player.as_ref().map_or(0., Player::position);
            remote.stopped(position);
        }
    }

    /// Plays other tracks from where it is, paused if it was.
    fn switch(&mut self, change: impl FnOnce(&mut Choice)) {
        let Some(player) = &self.player else {
            return;
        };
        let mut choice = player.choice.clone();
        change(&mut choice);
        let (file, headers, at) = (
            player.file.clone(),
            player.headers.clone(),
            player.position(),
        );
        // Still waiting for its first frame counts as playing.
        let paused =
            player.shared.clock.is_paused() && !player.shared.autoplay.load(Ordering::Acquire);
        let resumed = self.resumed;
        self.open(&file, headers.as_deref(), Some(at), Some(choice), !paused);
        self.resumed = resumed;
    }

    fn pause(&mut self, paused: bool) {
        if !paused {
            self.prepared = None;
        }
        if let Some(player) = &self.player {
            if !paused && player.shared.ended.load(Ordering::Acquire) {
                player.seek(0.);
            }
            player.shared.autoplay.store(false, Ordering::Release);
            player.shared.clock.pause(paused);
        }
        if paused {
            self.remember();
        }
    }

    /// Saves where the open file is; a server keeps its own.
    fn remember(&mut self) {
        if let Some(player) = &self.player
            && !player.file.contains("://")
        {
            self.places
                .keep(&player.file, player.position(), player.duration);
        }
        self.saved = Instant::now();
    }

    fn state(&mut self) -> Value {
        let Some(player) = &self.player else {
            return json!({
                "state": if self.error.is_some() { "error" } else { "idle" },
                "error": self.error,
                "next": self.queue.title(),
                "volume": self.volume,
                "muted": self.muted,
            });
        };
        let shared = &player.shared;
        let position = player.position();
        let ended = player.duration > 0. && position >= player.duration - 0.05;
        shared.ended.store(ended, Ordering::Release);
        let error = lock(&shared.error).clone();
        let paused = shared.clock.is_paused();
        let state = if error.is_some() {
            "error"
        } else if ended {
            "ended"
        } else if paused {
            "paused"
        } else {
            "playing"
        };
        let countdown = self.queue.update(
            state == "ended" && self.prepared.is_none(),
            self.prefs.autoplay,
        );
        if countdown == Some(0) {
            self.advance();
            return self.state();
        }
        let value = json!({
            "next": self.queue.title(),
            "countdown": countdown,
            "segment": self.queue.segment(position),
            "state": state,
            "file": self.title.as_deref().unwrap_or(&player.file),
            "remote": self.remote.is_some(),
            "position": position,
            "duration": player.duration,
            "volume": self.volume,
            "muted": self.muted,
            "resumed": self.resumed,
            "prepared": self.prepared,
            "preview": player.previews.picture(),
            "media": player.info,
            "preferences": self.prefs.value(),
            "format": *lock(&shared.format),
            "written": shared.written.load(Ordering::Relaxed),
            "dropped": shared.dropped.load(Ordering::Relaxed),
            "buffered": shared.clock.queued(),
            "error": error,
        });
        if (!paused && self.saved.elapsed() >= SAVE) || ended {
            self.remember();
        }
        if ended {
            self.end_remote();
        } else if let Some(remote) = &mut self.remote {
            remote.progress(position, paused);
        }
        value
    }
}

fn print(state: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{state}");
    let _ = out.flush();
}

fn main() {
    ffmpeg_next::init().expect("FFmpeg");
    ffmpeg_next::util::log::set_level(ffmpeg_next::util::log::Level::Error);
    let mut engine = Engine::new();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        arguments
            .iter()
            .position(|word| word == name)
            .and_then(|at| arguments.get(at + 1))
            .and_then(|value| value.parse::<f64>().ok())
    };
    if let Some(path) = arguments.first() {
        if let Some(volume) = flag("--volume") {
            engine.volume = volume as f32;
        }
        return play_alone(&mut engine, path, flag("--for"));
    }
    let number = |name: &str| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
    };
    if let Some(volume) = number("MATINEE_VOLUME") {
        engine.volume = volume as f32;
    }
    if let Ok(path) = std::env::var("MATINEE_OPEN") {
        engine.open(&path, None, number("MATINEE_START"), None, true);
    } else if let Some(play) = std::env::var("MATINEE_PLAY")
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    {
        engine.play(&play, false);
    }
    let (events, messages) = mpsc::channel();
    let sender = events.clone();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else {
                break;
            };
            match serde_json::from_str::<Value>(&line) {
                Ok(value) => {
                    let message = value.get("message").cloned().unwrap_or(value);
                    if sender.send(Event::Command(message)).is_err() {
                        return;
                    }
                },
                Err(_) => eprintln!("not a message: {line}"),
            }
        }
        let _ = sender.send(Event::Quit);
    });
    print(&engine.state());
    let mut told = Value::Null;
    loop {
        match messages.recv_timeout(TICK) {
            Ok(Event::Command(message)) => engine.obey(&message, &events),
            Ok(Event::Quit) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Event::Preview) | Err(RecvTimeoutError::Timeout) => {},
        }
        let state = engine.state();
        if state != told {
            print(&state);
            told = state;
        }
    }
    engine.remember();
    engine.end_remote();
    // The report's thread needs a moment before the process goes.
    thread::sleep(Duration::from_millis(300));
}

fn play_alone(engine: &mut Engine, path: &str, seconds: Option<f64>) {
    engine.open(path, None, Some(0.), None, true);
    let began = Instant::now();
    loop {
        thread::sleep(Duration::from_secs(1));
        let state = engine.state();
        eprintln!("{state}");
        let done = matches!(state["state"].as_str(), Some("ended" | "error" | "idle"));
        if done || seconds.is_some_and(|limit| began.elapsed().as_secs_f64() >= limit) {
            break;
        }
    }
}
