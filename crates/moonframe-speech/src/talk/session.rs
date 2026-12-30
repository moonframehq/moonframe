//! One conversation under way: the microphone, what was heard waiting to be
//! written down, and the answer being read.
//!
//! The microphone is closed while an answer is read, unless the user talks
//! over it with headphones on: without them it would hear the answer.

use {
    crate::{
        Cancel, Shared,
        audio::Audio,
        capture::{Heard, Listener},
        engine::Engine,
        local::Models,
        talk::{
            choices::Choices,
            mouth::{Mouth, Reader},
        },
        voice::{SpeechChunks, Wav},
    },
    moonframe_providers::Origin,
    std::{
        collections::VecDeque,
        sync::{Arc, mpsc},
        thread,
        time::{Duration, Instant},
    },
};

/// An answer nothing was added to for this long is taken for ended, so the
/// microphone never waits on a chat that went away.
const STALLED: Duration = Duration::from_secs(4);

/// How long the microphone may take to hand over what was being said.
const HANDING_OVER: Duration = Duration::from_secs(1);
const NO_SOUND: &str = "The microphone gave no sound. Allow it in your system's privacy settings, and check which one is picked.";
const NO_WORDS: &str = "No words were heard in what you said. Try again, closer to the microphone.";

/// Something that listens until dropped: the microphone, or a test's.
pub(super) trait Ear: Send {
    fn send_now(&self);
    fn finish(&self);
    fn finished(&self) -> bool;
}

impl Ear for Listener {
    fn send_now(&self) {
        Listener::send_now(self);
    }

    fn finish(&self) {
        Listener::finish(self);
    }

    fn finished(&self) -> bool {
        Listener::finished(self)
    }
}

pub(super) type Hears = Box<dyn Fn(Heard) + Send>;
/// Opens the microphone, ending what is said after so many quiet frames.
pub(super) type OpenEar = Arc<dyn Fn(usize, Hears) -> Result<Box<dyn Ear>, String> + Send + Sync>;

/// The answer being read, named by the chat's own key for it.
struct Reading {
    key: String,
    chunks: SpeechChunks,
    done: bool,
    /// The user had enough of it.
    hushed: bool,
    at: Instant,
}

struct Writing {
    cancel: Cancel,
    outcome: Shared<Option<Result<String, String>>>,
}

/// What happened since the last look, for the chat.
#[derive(Debug, PartialEq)]
pub(super) enum News {
    Said(String),
    Interrupted,
    Failed(String),
}

pub(super) struct Session {
    pub(super) owner: String,
    pub(super) origin: Origin,
    pub(super) engine: Engine,
    pub(super) reader: Option<Reader>,
    pub(super) muted: bool,
    pub(super) mouth: Mouth,
    /// The models are in memory, or why they can't be.
    pub(super) loaded: Shared<Option<Result<(), String>>>,
    ear: Option<Box<dyn Ear>>,
    open: OpenEar,
    wake: Arc<dyn Fn() + Send + Sync>,
    heard: mpsc::Receiver<(u64, Heard)>,
    hears: mpsc::Sender<(u64, Heard)>,
    /// Counts the microphone's openings: what an earlier one heard is late.
    opening: u64,
    hearing: bool,
    /// The microphone is to be opened again, once nobody is talking.
    stale: bool,
    level: f32,
    /// The user is done: what they said is written down, and that is all.
    finishing: Option<Instant>,
    /// A button press holds the words across pauses until release.
    pressed: Option<Instant>,
    words: String,
    /// The microphone gave no sound yet, not even a room's.
    silent: bool,
    sound: bool,
    /// The last thing said had no words in it.
    missed: bool,
    waiting: VecDeque<Wav>,
    writing: Option<Writing>,
    reading: Option<Reading>,
}

impl Session {
    /// Whether it hears or reads with the files `models`.
    pub(super) fn uses(&self, models: &Arc<Models>) -> bool {
        #[cfg(feature = "recognizers")]
        let hears = self.engine.local().map(|local| local.files());
        #[cfg(not(feature = "recognizers"))]
        let hears: Option<Arc<Models>> = None;
        let reads = self.reader.as_ref().and_then(|it| it.speaker.files());
        [hears, reads]
            .iter()
            .flatten()
            .any(|used| Arc::ptr_eq(used, models))
    }

    pub(super) fn new(
        (owner, origin): (String, Origin),
        engine: Engine,
        reader: Option<Reader>,
        mouth: Mouth,
        open: OpenEar,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (hears, heard) = mpsc::channel();
        Self {
            owner,
            origin,
            engine,
            reader,
            muted: false,
            mouth,
            loaded: Shared::default(),
            ear: None,
            open,
            wake,
            heard,
            hears,
            opening: 0,
            hearing: false,
            stale: false,
            level: 0.0,
            finishing: None,
            pressed: None,
            words: String::new(),
            silent: false,
            sound: false,
            missed: false,
            waiting: VecDeque::new(),
            writing: None,
            reading: None,
        }
    }

    pub(super) fn press(&mut self, choices: &Choices) -> Result<(), String> {
        self.pressed = Some(Instant::now());
        self.open_ear(choices)
    }

    pub(super) fn held(&self) -> bool {
        self.pressed.is_some()
    }

    pub(super) fn release(&mut self) {
        let Some(start) = self.pressed else {
            return;
        };
        if self.finishing() {
            return;
        }
        if start.elapsed() < crate::HOLD {
            self.pressed = None;
            return;
        }
        self.finish();
    }

    /// The answer `key` as it is so far. Each is read once.
    pub(super) fn say(&mut self, key: &str, text: &str, done: bool) {
        if self.finishing() || self.held() {
            return;
        }
        if self.reading.as_ref().is_none_or(|now| now.key != key) {
            self.reading = Some(Reading {
                key: key.to_owned(),
                chunks: SpeechChunks::default(),
                done: false,
                hushed: false,
                at: Instant::now(),
            });
        }
        let Some(reading) = self.reading.as_mut().filter(|now| !now.done) else {
            return;
        };
        reading.at = Instant::now();
        reading.done = done;
        if reading.hushed {
            return;
        }
        let pieces = if done {
            reading.chunks.finish(text)
        } else {
            reading.chunks.next(text)
        };
        if let Some(reader) = &self.reader {
            self.mouth.say(pieces, reader);
        }
    }

    /// Stops reading this answer, whatever of it is still to come.
    pub(super) fn hush(&mut self) {
        if let Some(reading) = &mut self.reading {
            reading.hushed = true;
        }
        self.mouth.stop();
    }

    /// Whether an answer is being read, the gaps between the sentences of
    /// one still arriving included.
    pub(super) fn speaking(&self) -> bool {
        let arriving = self.reading.as_ref().is_some_and(|reading| {
            !reading.done && !reading.hushed && reading.at.elapsed() < STALLED
        });
        arriving || self.mouth.speaking()
    }

    pub(super) fn send_now(&self) {
        if let Some(ear) = &self.ear {
            ear.send_now();
        }
    }

    /// Closes the microphone once what is being said now is in, for the
    /// conversation to end when it is written down.
    pub(super) fn finish(&mut self) {
        self.hush();
        self.missed = false;
        self.finishing.get_or_insert_with(Instant::now);
        if let Some(ear) = &self.ear {
            ear.finish();
        }
    }

    pub(super) fn finishing(&self) -> bool {
        self.finishing.is_some()
    }

    /// Once all there was to write down is, why nothing came of it, if
    /// something should have.
    pub(super) fn finished(&self) -> Option<Option<&'static str>> {
        let done = self.finishing()
            && self.ear.is_none()
            && self.writing.is_none()
            && self.waiting.is_empty();
        done.then_some(match (self.silent, self.missed) {
            (true, _) => Some(NO_SOUND),
            _ if self.held() && self.words.is_empty() => Some(NO_WORDS),
            (_, true) if !self.held() => Some(NO_WORDS),
            _ => None,
        })
    }

    pub(super) fn held_text(&self) -> Option<&str> {
        (!self.words.is_empty()).then_some(&self.words)
    }

    pub(super) fn silent(&self) -> bool {
        self.silent
    }

    pub(super) fn missed(&self) -> bool {
        self.missed
    }

    pub(super) fn state(&self) -> &'static str {
        if self.finishing() {
            "transcribing"
        } else if self.ear.is_none() && crate::lock(&self.loaded).is_none() {
            "starting"
        } else if self.speaking() {
            "speaking"
        } else if self.hearing {
            "hearing"
        } else if self.writing.is_some() || !self.waiting.is_empty() {
            "transcribing"
        } else if self.muted {
            "muted"
        } else {
            "listening"
        }
    }

    /// How loud what is heard or read is, from 0 to 1.
    pub(super) fn level(&self) -> f32 {
        if self.speaking() {
            self.mouth.level()
        } else if self.ear.is_some() {
            self.level
        } else {
            0.0
        }
    }

    /// Opens or closes the microphone, takes in what it heard, and has it
    /// written down. `sampling` is whether a voice is being tried, which it
    /// would hear as it would an answer.
    pub(super) fn look(&mut self, choices: &Choices, sampling: bool) -> Vec<News> {
        let mut news = Vec::new();
        // A quick tap switches to hands-free. Deliver even a very early
        // result before any later words.
        if !self.held() && !self.words.is_empty() {
            news.push(News::Said(std::mem::take(&mut self.words)));
        }
        // Close before draining events: a worker that finished between
        // ticks may have queued audio without ever reporting Speaking.
        if let Some(since) = self.finishing
            && (self.ear.as_ref().is_some_and(|ear| ear.finished())
                || since.elapsed() >= HANDING_OVER)
        {
            self.ear = None;
            self.hearing = false;
        }
        self.take_in(choices, &mut news);
        self.write_down(&mut news);
        if self.finishing() {
            return news;
        }
        let ready = matches!(*crate::lock(&self.loaded), Some(Ok(())));
        let aloud = sampling || self.speaking();
        // Capture from button down, even during cold model startup.
        // Transcription waits for the recognizer on its own worker.
        let wanted = (ready || self.held() || self.ear.is_some())
            && !self.muted
            && (choices.interrupt || !aloud);
        if self.stale && !self.hearing {
            self.ear = None;
        }
        if !wanted {
            if self.ear.take().is_some() {
                self.hearing = false;
                self.level = 0.0;
                self.opening += 1;
            }
        } else if self.ear.is_none()
            && let Err(problem) = self.open_ear(choices)
        {
            news.push(News::Failed(problem));
        }
        news
    }

    // Starting the worker here lets button-down capture immediately,
    // without waiting for the provider's next tick or loading the models.
    fn open_ear(&mut self, choices: &Choices) -> Result<(), String> {
        self.opening += 1;
        self.stale = false;
        let (opening, hears, wake) = (self.opening, self.hears.clone(), Arc::clone(&self.wake));
        let frames = (choices.pause * 50.0).round() as usize;
        self.ear = Some((self.open)(
            frames,
            Box::new(move |heard| {
                // Levels wait for the next look; the rest is news now.
                let quiet = matches!(heard, Heard::Level(_));
                if hears.send((opening, heard)).is_ok() && !quiet {
                    wake();
                }
            }),
        )?);
        Ok(())
    }

    /// Closes the microphone, to open again as `look` finds it wanted: with
    /// another pause, say. What is being said now is heard to its end first.
    pub(super) fn reopen(&mut self) {
        self.stale = true;
    }

    fn take_in(&mut self, choices: &Choices, news: &mut Vec<News>) {
        while let Ok((opening, heard)) = self.heard.try_recv() {
            if opening != self.opening {
                continue;
            }
            match heard {
                Heard::Level(level) => self.level = level,
                Heard::Silent(silent) => {
                    // A later opening's silence is a gate's, not a refusal.
                    self.silent = silent && !self.sound;
                    self.sound |= !silent;
                },
                Heard::Speaking => {
                    self.hearing = true;
                    self.sound = true;
                    self.silent = false;
                    self.missed = false;
                    if choices.interrupt && self.speaking() {
                        self.hush();
                        news.push(News::Interrupted);
                    }
                },
                Heard::Utterance(wav) => {
                    self.hearing = false;
                    self.waiting.push_back(wav);
                },
                Heard::Failed(problem) => {
                    self.ear = None;
                    news.push(News::Failed(problem));
                },
            }
        }
    }

    /// One at a time, so the words come in the order they were said.
    fn write_down(&mut self, news: &mut Vec<News>) {
        if let Some(writing) = &self.writing {
            let Some(result) = crate::lock(&writing.outcome).take() else {
                return;
            };
            self.writing = None;
            match result {
                Ok(text) if meaningful(&text) => {
                    self.missed = false;
                    if self.held() {
                        if !self.words.is_empty() {
                            self.words.push(' ');
                        }
                        self.words.push_str(text.trim());
                    } else {
                        news.push(News::Said(text));
                    }
                },
                Ok(_) => self.missed = true,
                Err(problem) => news.push(News::Failed(problem)),
            }
        }
        let Some(wav) = self.waiting.pop_front() else {
            return;
        };
        let writing = Writing {
            cancel: Cancel::default(),
            outcome: Shared::default(),
        };
        let (engine, wake) = (self.engine.clone(), Arc::clone(&self.wake));
        let (cancel, outcome) = (writing.cancel.clone(), Arc::clone(&writing.outcome));
        let spawned = thread::Builder::new()
            .name("voice-transcribe".into())
            .spawn(move || {
                let audio = Audio {
                    rate: wav.rate,
                    samples: wav
                        .samples
                        .iter()
                        .map(|sample| f32::from(*sample) / 32768.0)
                        .collect(),
                };
                let result = crate::run_engine(&engine, &audio, &cancel);
                *crate::lock(&outcome) = Some(result);
                wake();
            });
        match spawned {
            Ok(_) => self.writing = Some(writing),
            Err(error) => news.push(News::Failed(error.to_string())),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(writing) = &self.writing {
            writing.cancel.set();
        }
    }
}

/// Whether `text` says something: engines write a breath, a door or a cough
/// as one of these, or as nothing.
fn meaningful(text: &str) -> bool {
    const FILLERS: &[&str] = &[
        "ah", "eh", "er", "erm", "ha", "hm", "hmm", "huh", "mhm", "mm", "mmm", "oh", "uh", "uhm",
        "um", "umm",
    ];
    // Whisper names a sound in brackets: "[BLANK_AUDIO]", "(music)".
    let text = text.trim();
    let sound = (text.starts_with('[') && text.ends_with(']'))
        || (text.starts_with('(') && text.ends_with(')'));
    !sound
        && text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .any(|word| !FILLERS.contains(&word.to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use crate::talk::session::meaningful;

    #[test]
    fn a_breath_or_a_named_sound_is_no_message() {
        for nothing in ["", " . ", "Um.", "Uh, hmm", "[BLANK_AUDIO]", "(music)"] {
            assert!(!meaningful(nothing), "{nothing:?}");
        }
        for said in ["Yes.", "Um, stop", "7", "Oui", "はい"] {
            assert!(meaningful(said), "{said:?}");
        }
    }
}
