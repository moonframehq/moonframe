//! Moonframe's media engine. The `media` provider (crates/moonframe-media,
//! the `native` feature) starts it and relays: messages come on stdin as
//! `{"from": MOD, "message": ..., "token": N}` lines; it answers on stdout
//! with `{"publish": STATE}` lines (`app.media`) and `{"send": {"to": MOD,
//! "msg": ..., "token": N}}` lines (a reply to one mod, carrying the token
//! of the request it answers).
//!
//! Messages (`docs/media.md` has the whole of it):
//! `{ open = DOCUMENT }`, `"close"`, `"play"`, `"pause"`, `"toggle"`,
//! `{ seek = SECONDS }`, `{ scrub = SECONDS }`, `{ loop = { from, to } }`
//! or `{ loop = false }`, `{ volume = 0-1 }`, `{ preview = PIXELS }`,
//! `{ probe = PATH or { PATH, ... } }`, `{ peaks = { path, rate, from, to } }`,
//! `{ export = { path, codec, width, height, bitrate } }` and
//! `{ export = false }` to cancel.
//!
//! On its own, for trying without an app: `moonframe-media-engine probe
//! PATH`, `export DOCUMENT.json OUT.mp4 [hevc]`, `play DOCUMENT.json
//! [SECONDS]`.

// keep-sorted start
mod audio;
mod cache;
mod cli;
mod cut;
mod engine;
mod export;
mod files;
mod input;
mod output;
mod player;
mod probe;
mod render;
mod stills;
mod thumbs;
mod titles;
mod video;
mod waveform;
// keep-sorted end

use {
    serde_json::Value,
    std::{
        io::BufRead,
        sync::mpsc::{self, RecvTimeoutError},
        thread,
        time::{Duration, Instant},
    },
};

/// How often state goes out while something changes.
const TICK: Duration = Duration::from_millis(50);
/// How long state keeps going out after the last change, for what the
/// engine's threads finish on their own (a frame after a seek); a new ring
/// or size from the drawing thread wakes it whenever it comes.
const SETTLE: Duration = Duration::from_secs(1);

/// What wakes the engine's loop.
enum Inbox {
    /// A message from a mod, with its sender and token.
    Message(String, Value, Option<u64>),
    /// The preview went to a new ring or size: state to publish.
    Drawn,
    /// Stdin closed: the app is gone.
    Closed,
}

fn main() {
    if let Err(error) = ffmpeg_next::init() {
        eprintln!("FFmpeg: {error}");
        std::process::exit(1);
    }
    ffmpeg_next::util::log::set_level(ffmpeg_next::util::log::Level::Error);
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if !arguments.is_empty() {
        std::process::exit(cli::run(&arguments));
    }
    let mut engine = engine::Engine::new();
    let (sender, messages) = mpsc::channel::<Inbox>();
    let drawn = sender.clone();
    engine.when_drawn(move || {
        let _ = drawn.send(Inbox::Drawn);
    });
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else {
                break;
            };
            match serde_json::from_str::<Value>(&line) {
                Ok(value) => {
                    let from = value
                        .get("from")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let token = value.get("token").and_then(Value::as_u64);
                    let mut message = value.get("message").unwrap_or(&value).clone();
                    if let Some(real) = value.get("real").and_then(Value::as_object) {
                        input::named(&mut message, real);
                    }
                    if sender.send(Inbox::Message(from, message, token)).is_err() {
                        return;
                    }
                },
                Err(_) => eprintln!("not a message: {line}"),
            }
        }
        let _ = sender.send(Inbox::Closed);
    });
    engine.publish();
    let mut changed = Instant::now();
    loop {
        // While something moves, state goes out every tick, and for a
        // moment after the last change (a frame drawn after a seek, from the
        // preview's own thread); then nothing wakes the engine but a
        // message.
        let first = if engine.busy() || changed.elapsed() < SETTLE {
            match messages.recv_timeout(TICK) {
                Ok(inbox) => Some(inbox),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => None,
            }
        } else {
            match messages.recv() {
                Ok(inbox) => Some(inbox),
                Err(_) => break,
            }
        };
        // Everything waiting at once: of several seeks, the last is enough.
        let mut batch: Vec<(String, Value, Option<u64>)> = Vec::new();
        let mut closed = false;
        let mut drawn = false;
        for inbox in first.into_iter().chain(messages.try_iter()) {
            match inbox {
                Inbox::Message(from, message, token) => batch.push((from, message, token)),
                Inbox::Drawn => drawn = true,
                Inbox::Closed => closed = true,
            }
        }
        // One that also opens something does that, and is never skipped.
        let seeks = |message: &Value| {
            let has = |key: &str| message.get(key).is_some();
            (has("seek") || has("scrub")) && !(has("open") || has("clip") || has("cut"))
        };
        let last_seek = batch.iter().rposition(|(_, message, _)| seeks(message));
        for (index, (from, message, token)) in batch.iter().enumerate() {
            if seeks(message) && Some(index) != last_seek {
                continue;
            }
            engine.obey(from, *token, message);
        }
        if !batch.is_empty() || drawn {
            changed = Instant::now();
        }
        engine.tick();
        if engine.publish() {
            changed = Instant::now();
        }
        if closed {
            break;
        }
    }
}
