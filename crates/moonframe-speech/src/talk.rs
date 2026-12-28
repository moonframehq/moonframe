//! The `voice` native provider: a spoken conversation with a chat's agent.
//! The user talks, each pause ends what they said, and its words go to the
//! mod that started the conversation, which sends them; the agent's answer
//! comes back a little at a time and is read aloud, sentence by sentence.
//!
//! Nothing here sends to an agent or reads a chat, and what was said is
//! never published: only that mod gets it. By default it all runs on this
//! computer with no key (`local`), once the user had the models fetched.
//!
//! Messages, from the mods in `[settings] talkers`:
//! - `{ start = true }` begins a conversation, ending any other. Answered
//!   with `{ reply = "voice", action = "start", ok, error? }`; then
//!   `{ reply = "voice", said = text }` for each thing said,
//!   `{ reply = "voice", interrupted = true }` as the user talks over an
//!   answer, and `{ reply = "voice", ended = true, error? }` once it is over
//!   for another reason than `stop`.
//! - `{ stop = true }`, `{ mute = bool }`, `{ hush = true }` (no more of this
//!   answer), `{ now = true }` (what I said is done, don't wait).
//! - `{ say = key, text, done? }`: the answer `key` as it is so far.
//!
//! And from those in `managers`:
//! - `{ use = { listen?, speak?, voice?, language?, speed?, pause?,
//!   interrupt? } }` changes what the user picked.
//! - `{ sample = true }` reads a sentence with the voice picked.
//! - `{ download = true }` fetches the local models, whose licence the user
//!   accepted by asking; `{ remove = true }` deletes them.
//! - `{ refresh = true }` looks at the engines again.
//!
//! What it shares as `app.voice` is typed in types/moonframe.d.luau (`Voice`).

// keep-sorted start
mod choices;
mod local;
mod models;
mod mouth;
mod player;
mod session;
mod voices;
// keep-sorted end

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

use {
    crate::{
        HostEngine, Shared,
        capture::Listener,
        engine::{Engine, Engines, Status},
    },
    choices::Choices,
    local::{Local, Recognizer},
    models::{Models, State},
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, from_json, to_json},
    mouth::{Mouth, OpenOutput, Reader},
    player::Player,
    serde_json::{Value, json},
    session::{Ear, News, OpenEar, Session},
    std::{
        path::PathBuf,
        sync::{Arc, atomic::Ordering},
        thread,
        time::Duration,
    },
    voices::{Manner, Voice},
};

/// The engine and the voice that run here, by name.
const LOCAL: &str = "local";
const SAMPLE: &str = "Hello! This is how I sound when I read an answer to you.";
/// How often it looks whether the models may leave the memory.
const RESTING: Duration = Duration::from_secs(60);

pub(crate) fn native() -> Box<dyn Native> {
    let ear: OpenEar = Arc::new(|pause, hears| {
        Listener::start_with_pause(pause, hears)
            .map(|listener| Box::new(listener) as Box<dyn Ear>)
            .map_err(|error| error.to_string())
    });
    let profile = moonframe_providers::profile();
    let name = profile.map_or("voice.json".to_owned(), |name| format!("voice-{name}.json"));
    Box::new(Talk::new(
        moonframe_packages::paths::state_dir().join(name),
        moonframe_packages::paths::cache().join("voice"),
        ear,
        Arc::new(Player::open),
    ))
}

/// What the last look at the engines and the voices found.
#[derive(Default)]
struct Checked {
    engines: Vec<Status>,
    voices: Vec<(String, Option<String>)>,
}

struct Talk {
    file: PathBuf,
    ear: OpenEar,
    output: OpenOutput,
    talkers: Mods,
    managers: Mods,
    choices: Choices,
    engines: Engines,
    voices: Vec<Voice>,
    local: Arc<Local>,
    checked: Shared<Option<Checked>>,
    /// Looks under way: the last one to end counts.
    checking: Arc<std::sync::atomic::AtomicUsize>,
    session: Option<Session>,
    sample: Option<Mouth>,
    /// The local models were there at the last look.
    had_models: bool,
    error: Option<String>,
    last: Option<Value>,
}

impl Talk {
    fn new(file: PathBuf, models: PathBuf, ear: OpenEar, output: OpenOutput) -> Self {
        Self {
            local: Local::new(Models::new(models)),
            file,
            ear,
            output,
            talkers: Mods::default(),
            managers: Mods::default(),
            choices: Choices::default(),
            engines: Engines::default(),
            voices: Vec::new(),
            checked: Shared::default(),
            checking: Arc::default(),
            session: None,
            sample: None,
            had_models: false,
            error: None,
            last: None,
        }
    }

    /// Looks at the engines and voices off this thread: one may ask the
    /// login shell for a key.
    fn check(&self, host: &Handle) {
        let (engines, voices) = (self.engines.all.clone(), self.voices.clone());
        let (checked, checking) = (Arc::clone(&self.checked), Arc::clone(&self.checking));
        let host = host.clone();
        let turn = checking.fetch_add(1, Ordering::AcqRel) + 1;
        let spawned = thread::Builder::new()
            .name("voice-check".into())
            .spawn(move || {
                let found = Checked {
                    engines: engines.iter().map(Engine::check).collect(),
                    voices: voices
                        .iter()
                        .map(|voice| (voice.name.clone(), voice.speaker.check()))
                        .collect(),
                };
                if checking.load(Ordering::Acquire) == turn {
                    *crate::lock(&checked) = Some(found);
                    host.wake();
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(target: "moonframe::speech", "voice check: {error}");
        }
    }

    fn manner(&self, voice: &Voice) -> Manner {
        let picked = self.choices.voices.get(&voice.name).cloned();
        Manner {
            voice: picked
                .filter(|id| voice.choices.iter().any(|(known, _)| known == id))
                .or_else(|| voice.choices.first().map(|(id, _)| id.clone()))
                .unwrap_or_default(),
            language: self.choices.language.clone(),
            speed: self.choices.speed,
        }
    }

    fn reader(&self) -> Result<Reader, String> {
        let name = self.choices.speak.as_deref().unwrap_or(LOCAL);
        let voice = self
            .voices
            .iter()
            .find(|voice| voice.name == name)
            .ok_or_else(|| format!("No voice named `{name}`"))?;
        let checked = crate::lock(&self.checked);
        let found = checked.as_ref().map(|checked| &checked.voices);
        if let Some((_, Some(reason))) =
            found.and_then(|voices| voices.iter().find(|(known, _)| known == name))
        {
            return Err(reason.clone());
        }
        Ok(Reader {
            speaker: Arc::clone(&voice.speaker),
            manner: self.manner(voice),
        })
    }

    fn engine(&self) -> Result<Engine, String> {
        let name = self.choices.listen.as_deref().unwrap_or(LOCAL);
        let engine = self
            .engines
            .named(name)
            .ok_or_else(|| format!("No speech engine named `{name}`"))?;
        let checked = crate::lock(&self.checked);
        let found = checked.as_ref().map(|checked| &checked.engines);
        let status = found.and_then(|engines| engines.iter().find(|status| status.name == name));
        if let Some(reason) = status.and_then(|status| status.reason.clone()) {
            return Err(reason);
        }
        Ok(engine.clone())
    }

    fn begin(&mut self, host: &Handle, from: &str) -> Result<(), String> {
        let (engine, reader) = (self.engine()?, self.reader()?);
        if let Some(before) = self.session.take()
            && (before.owner != from || before.origin != host.origin())
        {
            tell(host, &before, &json!({ "reply": "voice", "ended": true }));
        }
        self.sample = None;
        let waker = host.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || waker.wake());
        let session = Session::new(
            (from.to_owned(), host.origin()),
            engine,
            reader,
            Mouth::new(Arc::clone(&self.output))?,
            Arc::clone(&self.ear),
            Arc::clone(&wake),
        );
        self.load(&session, wake)?;
        self.session = Some(session);
        Ok(())
    }

    /// Has the models it needs in memory before anybody has spoken.
    fn load(&self, session: &Session, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
        let hears = session.engine.name == LOCAL;
        let reads = self.choices.speak.as_deref().unwrap_or(LOCAL) == LOCAL;
        if !hears && !reads {
            *crate::lock(&session.loaded) = Some(Ok(()));
            return Ok(());
        }
        let (local, loaded) = (Arc::clone(&self.local), Arc::clone(&session.loaded));
        thread::Builder::new()
            .name("voice-load".into())
            .spawn(move || {
                let mut result = Ok(());
                if hears {
                    result = local.stt().map(drop);
                }
                if reads && result.is_ok() {
                    result = local.tts().map(drop);
                }
                *crate::lock(&loaded) = Some(result);
                wake();
            })
            .map(drop)
            .map_err(|error| format!("Could not load the voice models: {error}"))
    }

    /// Ends the conversation, telling the chat why.
    fn end(&mut self, host: &Handle, error: Option<String>) {
        if let Some(session) = self.session.take() {
            let told = json!({ "reply": "voice", "ended": true, "error": error });
            tell(host, &session, &told);
        }
        self.error = error;
    }

    fn change(&mut self, host: &Handle, change: &Value) {
        let next = self.choices.with(change);
        if next == self.choices {
            return;
        }
        let engines = next.listen != self.choices.listen || next.speak != self.choices.speak;
        let pause = next.pause != self.choices.pause;
        self.choices = next;
        self.error = self.choices.save(&self.file).err();
        // Another engine is another conversation: this one ends, and says so.
        if engines {
            self.end(host, None);
            return;
        }
        let reader = self.reader();
        if let (Some(session), Ok(reader)) = (&mut self.session, reader) {
            session.reader = reader;
            if pause {
                session.reopen();
            }
        }
    }

    fn read_sample(&mut self) {
        let read = self.reader().and_then(|reader| {
            let mouth = match self.sample.take() {
                Some(mouth) => mouth,
                None => Mouth::new(Arc::clone(&self.output))?,
            };
            mouth.stop();
            mouth.say(vec![SAMPLE.to_owned()], &reader);
            Ok(mouth)
        });
        match read {
            Ok(mouth) => self.sample = Some(mouth),
            Err(problem) => self.error = Some(problem),
        }
    }

    fn remove(&mut self, host: &Handle) {
        self.end(host, None);
        self.sample = None;
        self.local.unload();
        self.error = self.local.models.remove().err();
        self.check(host);
    }

    fn publish(&mut self, host: &Handle) {
        let checked = crate::lock(&self.checked);
        let statuses = checked.as_ref();
        let engines: Vec<Value> = self
            .engines
            .all
            .iter()
            .map(|engine| {
                let list = statuses.map_or(&[][..], |checked| &checked.engines);
                engine.publish(list.iter().find(|status| status.name == engine.name))
            })
            .collect();
        let voices: Vec<Value> = self
            .voices
            .iter()
            .map(|voice| {
                let list = statuses.map_or(&[][..], |checked| &checked.voices);
                let found = list.iter().find(|(name, _)| *name == voice.name);
                voice.publish(found.map(|(_, reason)| reason))
            })
            .collect();
        let looked = statuses.is_some();
        drop(checked);
        let (done, total) = self.local.models.amount();
        let (state, problem) = match self.local.models.state() {
            State::Missing => ("missing", None),
            State::Downloading => ("downloading", None),
            State::Ready => ("ready", None),
            State::Failed(problem) => ("failed", Some(problem)),
        };
        let speak = self.choices.speak.as_deref().unwrap_or(LOCAL);
        let voice = self.voices.iter().find(|voice| voice.name == speak);
        let session = self.session.as_ref();
        let reading = session.and_then(|session| session.mouth.problem());
        let mut value = json!({
            "looked": looked,
            // The user picked what hears and what reads.
            "chosen": self.choices.listen.is_some() && self.choices.speak.is_some(),
            "state": session.map_or("off", Session::state),
            "muted": session.is_some_and(|session| session.muted),
            // In a few steps: each is a frame drawn.
            "level": session.map_or(0.0, |session| (session.level() * 8.0).round() / 8.0),
            "sampling": self.sample.as_ref().is_some_and(Mouth::speaking),
            "engines": engines,
            "voices": voices,
            "listen": self.choices.listen.as_deref().unwrap_or(LOCAL),
            "speak": speak,
            "voice": voice.map(|voice| self.manner(voice).voice),
            "language": self.choices.language,
            "languages": speech_engine::LANGUAGES.iter()
                .map(|(id, name)| json!({ "id": id, "name": name }))
                .collect::<Vec<_>>(),
            "speed": tenths(self.choices.speed),
            "pause": tenths(self.choices.pause),
            "interrupt": self.choices.interrupt,
            "models": {
                "state": state,
                "percent": (done * 100).checked_div(total).unwrap_or(0),
                "size": total,
            },
        });
        if let Some(problem) = problem {
            value["models"]["error"] = json!(problem);
        }
        if let Some(session) = session {
            value["owner"] = json!(session.owner);
            if let Some(window) = session.origin.window() {
                value["window"] = json!(window);
            }
        }
        if let Some(error) = self.error.clone().or(reading) {
            value["error"] = json!(error);
        }
        if self.last.as_ref() != Some(&value) {
            host.publish_json(&value);
            self.last = Some(value);
        }
    }
}

impl Native for Talk {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.talkers = Mods::from_settings(host.settings(), "talkers");
        self.managers = Mods::from_settings(host.settings(), "managers");
        self.choices = Choices::load(&self.file);
        let title = "On this computer (Parakeet)";
        let recognizer = HostEngine::new(LOCAL, title, Recognizer(Arc::clone(&self.local)));
        self.engines = Engines::read_with(host.settings(), &[recognizer]);
        let (voices, problems) = Voice::all(host.settings(), &self.local);
        self.voices = voices;
        for problem in self.engines.problems.iter().chain(&problems) {
            tracing::warn!(target: "moonframe::speech", "{problem}");
        }
        self.had_models = self.local.models.ready();
        self.check(host);
        self.publish(host);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.session.is_some()
            || self.sample.is_some()
            || self.local.loaded()
            || self.local.models.state() == State::Downloading
    }

    fn next_tick(&self) -> Option<Duration> {
        let busy = self.session.is_some()
            || self.sample.is_some()
            || self.local.models.state() == State::Downloading;
        (!busy).then_some(RESTING)
    }

    fn tick(&mut self, host: &Handle) {
        let has_models = self.local.models.ready();
        if has_models != self.had_models {
            self.had_models = has_models;
            self.check(host);
        }
        if let Some(session) = &mut self.session {
            let failed = match &*crate::lock(&session.loaded) {
                Some(Err(problem)) => Some(problem.clone()),
                _ => None,
            };
            if let Some(problem) = failed {
                self.end(host, Some(problem));
            }
        }
        let sampling = self.sample.as_ref().is_some_and(Mouth::speaking);
        let news = match &mut self.session {
            Some(session) => session.look(&self.choices, sampling),
            None => Vec::new(),
        };
        for item in news {
            let Some(session) = &self.session else {
                break;
            };
            match item {
                News::Said(text) => {
                    self.error = None;
                    tell(host, session, &json!({ "reply": "voice", "said": text }));
                },
                News::Interrupted => {
                    tell(
                        host,
                        session,
                        &json!({ "reply": "voice", "interrupted": true }),
                    );
                },
                News::Failed(problem) => self.end(host, Some(problem)),
            }
        }
        if self.sample.as_ref().is_some_and(|mouth| !mouth.speaking()) {
            let mouth = self.sample.take();
            self.error = mouth
                .and_then(|mouth| mouth.problem())
                .or(self.error.take());
        }
        if self.session.is_none() && self.sample.is_none() {
            self.local.rest();
        }
        self.publish(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        let flag = |key: &str| message.get(key).and_then(Value::as_bool);
        let on = |key: &str| flag(key) == Some(true);
        if self.managers.allows(from) {
            if let Some(change) = message.get("use") {
                self.change(host, change);
            } else if on("sample") {
                self.error = None;
                self.read_sample();
            } else if on("download") {
                let (waker, local) = (host.clone(), Arc::clone(&self.local));
                self.error = None;
                local.models.download(move || {
                    waker.wake();
                });
            } else if on("remove") {
                self.remove(host);
            } else if on("refresh") {
                self.check(host);
            }
        }
        if self.talkers.allows(from) {
            if on("start") {
                let begun = self.begin(host, from);
                self.error = begun.as_ref().err().cloned();
                let answer = json!({
                    "reply": "voice", "action": "start", "ok": begun.is_ok(), "error": begun.err(),
                });
                send(host, from, &answer);
            }
            let origin = host.origin();
            let mine = self
                .session
                .as_mut()
                .filter(|session| session.owner == from && session.origin == origin);
            if let Some(session) = mine {
                if let Some(key) = message.get("say").and_then(Value::as_str) {
                    let text = message.get("text").and_then(Value::as_str);
                    session.say(key, text.unwrap_or_default(), on("done"));
                } else if on("hush") {
                    session.hush();
                } else if on("now") {
                    session.send_now();
                } else if let Some(muted) = flag("mute") {
                    session.muted = muted;
                } else if on("stop") {
                    self.session = None;
                    self.error = None;
                }
            }
        }
        self.publish(host);
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.local.models.stop();
    }
}

/// As JSON shows it: 0.9, not 0.8999999761581421.
fn tenths(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

fn tell(host: &Handle, session: &Session, value: &Value) {
    if let Ok(data) = from_json(value) {
        host.send_to_origin(session.origin, &session.owner, data);
    }
}

fn send(host: &Handle, to: &str, value: &Value) {
    if let Ok(data) = from_json(value) {
        host.send(to, data);
    }
}
