//! What the engine does with each message, and the state it publishes as
//! `app.media`.

use {
    crate::{
        cut,
        export::{Export, Options},
        files::Files,
        input,
        player::Player,
        probe,
        stills::Stills,
        waveform,
    },
    moonframe_edit::Document,
    moonframe_media::peaks,
    serde_json::{Value, json},
    std::{
        io::Write,
        time::{Duration, Instant},
    },
};

/// The most peaks one reply carries: a provider line holds 10,000 values.
const MOST_PEAKS: usize = 8000;
/// The most files `app.media.files` lists: each takes about 22 values of
/// the 10,000 a publish may hold, and the rest of the state needs room.
const MOST_FILES: usize = 300;

/// Files probed outside the document that stay in `app.media.files`, the
/// newest first.
const RECENT: usize = 32;

/// How long a clip plays on after its player last said it is on screen: a
/// player in a tab or window that closed says nothing.
const UNWATCHED: Duration = Duration::from_secs(4);

pub struct Engine {
    player: Player,
    files: Files,
    stills: Stills,
    /// The one file open with `clip` or the cut open with `cut`, and when it
    /// was last watched.
    clip: Option<(String, Instant)>,
    /// The cut open, as it was asked for, its place and play aside.
    cut: Value,
    export: Option<Export>,
    /// Whether a document is open.
    open: bool,
    /// Files probed outside the document, the newest last.
    probed: std::collections::VecDeque<String>,
    error: Option<String>,
    told: Value,
}

impl Engine {
    pub fn new() -> Self {
        // A ring of its own, so two apps playing don't share one.
        let ring = format!("{}-{}", moonframe_media::RING, std::process::id());
        Self {
            player: Player::new(&ring),
            files: Files::new(),
            stills: Stills::new(),
            clip: None,
            cut: Value::Null,
            export: None,
            open: false,
            probed: std::collections::VecDeque::new(),
            error: None,
            told: Value::Null,
        }
    }

    pub fn obey(&mut self, from: &str, token: Option<u64>, message: &Value) {
        let number = |key: &str| message.get(key).and_then(Value::as_f64);
        match message {
            Value::String(word) => self.word(word),
            Value::Object(fields) => {
                if let Some(document) = fields.get("open") {
                    (self.clip, self.cut) = (None, Value::Null);
                    self.open(document);
                } else if let Some(clip) = fields.get("clip") {
                    self.clip(clip);
                } else if let Some(cut) = fields.get("cut") {
                    self.cut(cut);
                } else if fields.contains_key("watching") {
                    self.watched();
                } else if let Some(asked) = fields.get("still") {
                    let from = from.to_owned();
                    self.stills.want(asked.clone(), move |reply| {
                        send(&from, token, &json!({ "still": reply }));
                    });
                } else if let Some(word) = ["play", "pause", "toggle", "close"]
                    .into_iter()
                    .find(|word| fields.contains_key(*word))
                {
                    self.word(word);
                } else if let Some(at) = number("seek").or(number("scrub")) {
                    self.player.seek(at);
                } else if let Some(delta) = number("step") {
                    self.player.step(delta.round() as i64);
                } else if let Some(rate) = number("rate") {
                    self.player.set_rate(rate);
                } else if let Some(range) = fields.get("loop") {
                    let from = range.get("from").and_then(Value::as_f64);
                    let to = range.get("to").and_then(Value::as_f64);
                    self.player.set_loop(from.zip(to));
                } else if let Some(volume) = number("volume") {
                    self.player.set_volume(volume as f32);
                } else if let Some(longest) = number("preview") {
                    self.player.set_preview(longest as u32);
                } else if let Some(paths) = fields.get("probe") {
                    for path in paths
                        .as_array()
                        .map_or_else(|| vec![paths], |list| list.iter().collect())
                    {
                        if let Some(path) = path.as_str() {
                            self.files.want(path);
                            self.probed
                                .retain(|probed| input::path(probed) != input::path(path));
                            self.probed.push_back(path.to_owned());
                            if self.probed.len() > RECENT {
                                self.probed.pop_front();
                            }
                        }
                    }
                } else if let Some(paths) = fields.get("refresh") {
                    for path in paths
                        .as_array()
                        .map_or_else(|| vec![paths], |list| list.iter().collect())
                    {
                        if let Some(path) = path.as_str() {
                            self.files.refresh(path);
                            self.player.forget(path);
                        }
                    }
                } else if let Some(asked) = fields.get("peaks") {
                    let reply = self.peaks(asked);
                    send(from, token, &json!({ "peaks": reply }));
                } else if let Some(export) = fields.get("export") {
                    self.export(export);
                } else if fields.contains_key("connected") {
                    // Said hello: tell everything again.
                    self.told = Value::Null;
                } else {
                    eprintln!("unknown message {message}");
                }
            },
            _ => eprintln!("unknown message {message}"),
        }
    }

    fn word(&mut self, word: &str) {
        match word {
            "toggle" if self.player.playing() => self.player.pause(),
            "play" | "toggle" => {
                self.watched();
                self.player.play();
            },
            "pause" => self.player.pause(),
            "watching" => self.watched(),
            "close" => {
                (self.clip, self.cut) = (None, Value::Null);
                self.player.pause();
                self.player.set_loop(None);
                self.player.set_rate(1.);
                self.player.set_document(Document::default());
                self.player.seek(0.);
                self.open = false;
            },
            _ => eprintln!("unknown message {word}"),
        }
    }

    /// `{ path, at?, play? }`: one file, from its start or `at` seconds in,
    /// without a document of the app's own.
    fn clip(&mut self, asked: &Value) {
        let path = asked["path"].as_str().unwrap_or_default();
        self.player.pause();
        self.player.set_rate(1.);
        self.clip = Some((path.to_owned(), Instant::now()));
        self.cut = Value::Null;
        match probe::probe(path) {
            Ok(found) => self.open(&whole(path, &found)),
            Err(error) => self.error = Some(error),
        }
        if self.error.is_some() {
            return self.nothing();
        }
        self.player.seek(asked["at"].as_f64().unwrap_or(0.));
        if asked["play"] == json!(true) {
            self.player.play();
        }
    }

    /// `{ id, shots, titles, music, at, play }`: a small edit (`cut.rs`). The
    /// one that is open keeps its place unless `at` is said, and goes on as
    /// it was unless `play` is; another starts at `from`.
    fn cut(&mut self, asked: &Value) {
        let mut cut = asked.clone();
        if let Some(fields) = cut.as_object_mut() {
            for how in ["at", "from", "play"] {
                fields.remove(how);
            }
        }
        let id = asked["id"].as_str().unwrap_or_default();
        let same = self.clip.as_ref().is_some_and(|(open, _)| open == id);
        if !same {
            self.player.pause();
            self.player.set_loop(None);
            self.player.set_rate(1.);
        }
        self.clip = Some((id.to_owned(), Instant::now()));
        if !same || self.cut != cut || !self.open {
            match cut::document(&cut, probe::probe) {
                Ok(document) => self.open(&document),
                Err(error) => self.error = Some(error),
            }
            if self.error.is_some() {
                return self.nothing();
            }
            self.cut = cut;
        }
        let end = self.player.document().duration();
        let from = (!same).then(|| asked["from"].as_f64().unwrap_or(0.));
        if let Some(at) = asked["at"].as_f64().or(from) {
            self.player.seek(at.clamp(0., end));
        } else if self.player.position() > end {
            self.player.seek(end);
        }
        // Plays, or pauses what plays: only when it is this one.
        let play = if asked["play"] == json!("toggle") {
            Some(!(same && self.player.playing()))
        } else {
            asked["play"].as_bool()
        };
        match play {
            Some(true) if self.error.is_none() => self.player.play(),
            Some(false) => self.player.pause(),
            _ => {},
        }
    }

    /// What was asked for would not open: nothing is open then, never what
    /// was before, which may be another component's to save.
    fn nothing(&mut self) {
        self.player.pause();
        self.player.set_document(Document::default());
        (self.open, self.cut) = (false, Value::Null);
    }

    /// Its player is on screen.
    fn watched(&mut self) {
        if let Some((_, at)) = &mut self.clip {
            *at = Instant::now();
        }
    }

    fn open(&mut self, document: &Value) {
        // Held to an edit's bounds (size, frame rate, times): an edit file
        // may come from anyone, and the picture and the export follow it.
        match Document::from_value(document.clone())
            .and_then(|document| document.within_bounds().map(|()| document))
        {
            Ok(document) => {
                for media in document.media.values() {
                    self.files.want(&media.path);
                }
                self.player.set_document(document);
                self.open = true;
                self.error = None;
            },
            Err(error) => self.error = Some(error),
        }
    }

    fn export(&mut self, asked: &Value) {
        if asked.is_null() || *asked == json!(false) {
            if let Some(export) = &self.export {
                export.cancel();
            }
            return;
        }
        if self.export.as_ref().is_some_and(Export::running) {
            self.error = Some("an export is running; cancel it first".into());
            return;
        }
        match Options::from_value(asked) {
            Ok(options) => {
                self.export = Some(Export::start((*self.player.document()).clone(), options));
                self.error = None;
            },
            Err(error) => self.error = Some(error),
        }
    }

    /// `{ path, rate, from, to }`: a file's peaks over `from .. to`
    /// seconds (all of it by default), at most `rate` a second (100).
    fn peaks(&self, asked: &Value) -> Value {
        let path = asked
            .get("path")
            .or(Some(asked))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let number = |key: &str| asked.get(key).and_then(Value::as_f64);
        // The one the state lists by that path.
        let listed = self.listed();
        let name = listed.iter().find(|name| input::path(name) == path);
        let Some(file) = self.files.peaks_file(name.map_or(path, String::as_str)) else {
            return json!({ "path": path, "pending": true });
        };
        let Some(all) = waveform::read(std::path::Path::new(&file)) else {
            return json!({ "path": path, "error": "the peaks could not be read" });
        };
        let per_second = f64::from(peaks::PER_SECOND);
        let from = number("from").unwrap_or(0.).max(0.);
        let first = ((from * per_second) as usize).min(all.len());
        let last = number("to").map_or(all.len(), |to| {
            ((to * per_second).ceil() as usize).clamp(first, all.len())
        });
        let rate = number("rate").unwrap_or(per_second).clamp(0.01, per_second);
        let most =
            (((last - first) as f64 * rate / per_second).ceil() as usize).clamp(1, MOST_PEAKS);
        let (values, rate) = peaks::reduce(&all[first..last], per_second, most);
        let values: Vec<f64> = values
            .iter()
            .map(|peak| (f64::from(*peak) * 1000.).round() / 1000.)
            .collect();
        json!({ "path": path, "rate": rate, "from": first as f64 / per_second, "values": values })
    }

    /// Calls `then`, from the drawing thread, each time the preview goes to
    /// a new ring or size: state to publish with no message to say so.
    pub fn when_drawn(&self, then: impl Fn() + Send + 'static) {
        self.player.when_drawn(then);
    }

    /// Whether anything moves on its own: playing, an export, a file
    /// being probed. While nothing does, the engine waits for a message.
    pub fn busy(&self) -> bool {
        self.player.playing()
            || self.export.as_ref().is_some_and(Export::running)
            || self.files.busy()
    }

    pub fn tick(&mut self) {
        if self.player.playing()
            && self
                .clip
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() > UNWATCHED)
        {
            self.player.pause();
        }
        self.player.tick();
    }

    /// Every file the state lists: the document's, then those probed
    /// outside it, each once.
    fn listed(&self) -> Vec<String> {
        let document = self.player.document();
        let mut paths: Vec<String> = Vec::new();
        for path in document
            .media
            .values()
            .map(|media| media.path.as_str())
            .chain(self.probed.iter().map(String::as_str))
        {
            if !paths.iter().any(|p| input::path(p) == input::path(path)) {
                paths.push(path.to_owned());
            }
        }
        paths
    }

    fn state(&self) -> Value {
        let shared = &self.player.shared;
        let (width, height) = *shared
            .size
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let round = |value: f64| (value * 1000.).round() / 1000.;
        let listed = self.listed();
        let document = self.player.document();
        json!({
            "ready": true,
            "ring": self.player.ring(),
            "color": "rec709",
            "open": self.open,
            "clip": self.clip.as_ref().map(|(name, _)| input::path(name)),
            "playing": self.player.playing(),
            "playhead": round(self.player.position()),
            "frame": self.player.frame(),
            "duration": round(document.duration()),
            "fps": document.fps,
            "rate": self.player.rate(),
            "loop": self.player.looping().map(|(from, to)| json!({ "from": from, "to": to })),
            "volume": self.player.volume(),
            "preview": {
                "width": width,
                "height": height,
                "written": shared.written.load(std::sync::atomic::Ordering::Relaxed),
                "skipped": shared.skipped.load(std::sync::atomic::Ordering::Relaxed),
            },
            // At most MOST_FILES files, so a big project never takes the
            // publish past the provider's limit and stops the playhead and
            // the export's progress reaching the app; `files_left_out` says
            // how many more there are.
            "files": self.files.table(listed.iter().take(MOST_FILES).map(String::as_str)),
            "files_left_out": listed.len().saturating_sub(MOST_FILES),
            "export": self.export.as_ref().map(Export::state),
            "error": self.error,
        })
    }

    /// Publishes the state if it changed.
    /// Publishes the state if it changed, saying whether it did.
    pub fn publish(&mut self) -> bool {
        let state = self.state();
        if state == self.told {
            return false;
        }
        line(&json!({ "publish": state }));
        self.told = state;
        true
    }
}

/// The document that plays all of the file at `path`, which `found` says
/// what it holds.
fn whole(path: &str, found: &Value) -> Value {
    let has = |key: &str| found[key] == json!(true);
    let size = |key: &str, or: u64| found[key].as_u64().filter(|n| *n > 0).unwrap_or(or);
    let tracks: Vec<Value> = ["video", "audio"]
        .into_iter()
        .filter(|kind| has(kind))
        .map(|kind| {
            json!({ "id": kind, "kind": kind, "clips": [
                { "id": format!("{kind}-1"), "media": "clip", "start": 0, "in": 0, "duration": found["duration"] },
            ] })
        })
        .collect();
    json!({
        "fps": found["fps"].as_f64().filter(|fps| *fps >= 1.).unwrap_or(30.),
        "width": size("width", 1280),
        "height": size("height", 720),
        "media": { "clip": { "path": path } },
        "tracks": tracks,
    })
}

fn send(to: &str, token: Option<u64>, msg: &Value) {
    line(&json!({ "send": { "to": to, "msg": msg, "token": token } }));
}

fn line(value: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}
