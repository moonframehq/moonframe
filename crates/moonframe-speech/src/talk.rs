//! The `voice` native provider: a spoken conversation with a chat's agent.
//! The user talks, each pause ends what they said, and its words go to the
//! mod that started the conversation, which sends them; the agent's answer
//! comes back a little at a time and is read aloud, sentence by sentence.
//!
//! Nothing here sends to an agent or reads a chat, and what was said is
//! never published: only that mod gets it. By default it all runs on this
//! computer with no key, once the user had the models fetched (see [`Store`]).
//!
//! Messages, from the mods in `[settings] talkers`:
//! - `{ start = true }` begins a conversation, ending any other. Answered
//!   with `{ reply = "voice", action = "start", ok, error? }`; then
//!   `{ reply = "voice", said = text }` for each thing said,
//!   `{ reply = "voice", interrupted = true }` as the user talks over an
//!   answer, and `{ reply = "voice", ended = true, error? }` once it is over
//!   for another reason than `stop`.
//! - Add `hold = true` to start on button down, then send `{ release = true }`.
//!   A tap continues hands-free. A hold sends one `said` with `held = true`
//!   after release, then ends.
//! - `{ finish = true }`: the user is done. What they were saying is written
//!   down and told as `said`, and then the conversation ends.
//! - `{ stop = true }` (at once, whatever was being said), `{ mute = bool }`, `{ hush = true }` (no more of this
//!   answer), `{ now = true }` (what I said is done, don't wait).
//! - `{ say = key, text, done? }`: the answer `key` as it is so far.
//!
//! And from those in `managers`:
//! - `{ use = { listen?, hears?, speak?, voice?, language?, speed?, pause?,
//!   interrupt? } }` changes what the user picked: `hears` is what they
//!   speak, for an engine that hears one language at a time, and `language`
//!   what they are answered in.
//! - `{ sample = true }` reads a sentence with the voice picked.
//! - `{ download = { listen?, speak?, language? } }` fetches the model of the
//!   engine and of the voice named, whose licence the user accepted by
//!   asking; `{ remove = { … } }` deletes them.
//! - `{ refresh = true }` looks at the engines again.
//! - `{ server = { add = address, key_env? } }` asks a speech server what it
//!   has and adds it, answered with `{ reply = "voice", action = "server", add
//!   = address, ok, error? }`; `{ server = { find = true } }` asks the ones
//!   running on this computer, and `{ server = { remove = address } }` takes
//!   one off.
//!
//! What it shares as `app.voice` is typed in types/moonframe.d.luau (`Voice`).

// keep-sorted start
mod choices;
mod mouth;
mod player;
mod servers;
mod session;
mod voices;
// keep-sorted end

#[cfg(all(test, feature = "parakeet", feature = "tinyasr"))]
#[allow(clippy::unwrap_used)]
mod tests;

use {
    crate::{
        HostEngine, Shared,
        capture::Listener,
        engine::{Engine, Engines, Place, Status},
        local::{Models, RESTING, Store},
    },
    choices::Choices,
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, Origin, from_json, to_json},
    mouth::{Mouth, OpenOutput, Reader},
    player::Player,
    serde_json::{Value, json},
    servers::Server,
    session::{Ear, News, OpenEar, Session},
    std::{
        path::PathBuf,
        sync::{Arc, atomic::Ordering},
        thread,
        time::Duration,
    },
    voices::{Manner, Voice},
};

/// The voice that runs here, by name. What heard was called so too, before
/// there was more than one.
const LOCAL: &str = "local";
const SAMPLE: &str = "Hello! This is how I sound when I read an answer to you.";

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
        Store::shared(),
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
    /// The names of those on the user's own servers.
    served: Vec<String>,
    voices: Vec<Voice>,
    store: Arc<Store>,
    checked: Shared<Option<Checked>>,
    /// Looks under way: the last one to end counts.
    checking: Arc<std::sync::atomic::AtomicUsize>,
    /// The last look for speech servers: under way, or what it found.
    looking: bool,
    /// The servers taken off since that look began: it may still find them.
    removed: Vec<String>,
    found: Shared<Option<Result<Vec<Server>, String>>>,
    server_error: Option<String>,
    /// Who is told how the look for the address they gave went.
    adding: Option<Adding>,
    session: Option<Session>,
    sample: Option<Mouth>,
    /// The model that reads it, if it runs here.
    sampled: Option<Arc<Models>>,
    /// The models fetched and deleted at the last look.
    changes: u64,
    error: Option<String>,
    last: Option<Value>,
}

impl Talk {
    fn new(file: PathBuf, store: Arc<Store>, ear: OpenEar, output: OpenOutput) -> Self {
        Self {
            store,
            file,
            ear,
            output,
            talkers: Mods::default(),
            managers: Mods::default(),
            choices: Choices::default(),
            engines: Engines::default(),
            served: Vec::new(),
            voices: Vec::new(),
            checked: Shared::default(),
            checking: Arc::default(),
            looking: false,
            removed: Vec::new(),
            found: Shared::default(),
            server_error: None,
            adding: None,
            session: None,
            sample: None,
            sampled: None,
            changes: 0,
            error: None,
            last: None,
        }
    }

    /// The engines and voices the settings name, and those of the servers.
    fn read_engines(&mut self, host: &Handle) {
        let servers = &self.choices.servers;
        let hosts: Vec<HostEngine> = servers.iter().flat_map(Server::engines).collect();
        self.served = hosts.iter().map(|host| host.name.clone()).collect();
        let place = Place {
            #[cfg(feature = "recognizers")]
            store: Arc::clone(&self.store),
        };
        self.engines = Engines::read_with(host.settings(), &hosts, &place);
        // Picked when it was always there, by settings that may be the
        // user's own copy from then.
        #[cfg(feature = "parakeet")]
        if self.choices.listen.as_deref() == Some(LOCAL)
            && self.engines.named(LOCAL).is_none()
            && self.engines.here().is_none()
        {
            self.engines.add_parakeet(LOCAL, &place);
        }
        self.speak();
        let (mut voices, problems) = Voice::all(host.settings(), &self.store);
        voices.extend(self.choices.servers.iter().flat_map(Server::voices));
        self.voices = voices;
        for problem in self.engines.problems.iter().chain(&problems) {
            tracing::warn!(target: "moonframe::speech", "{problem}");
        }
    }

    /// Has the engines hear what the user speaks: what they picked, or the
    /// language they are answered in.
    fn speak(&mut self) {
        #[cfg(feature = "recognizers")]
        {
            let picked = self.choices.hears.as_deref();
            let languages: Vec<&str> = picked
                .into_iter()
                .chain([&*self.choices.language])
                .collect();
            self.engines.speak(&languages);
        }
    }

    /// The name of what hears: the user's pick, or the app's until there is
    /// one. A server the user added is only ever used once picked, and what
    /// was picked to hear on this computer only gives way to what does.
    fn listen(&self) -> &str {
        let instead = match self.choices.listen.as_deref() {
            Some(LOCAL) if self.engines.named(LOCAL).is_none() => self.engines.here(),
            Some(name) => return name,
            None => self.engines.first(&self.served),
        };
        instead.map_or("", |engine| &engine.name)
    }

    /// The language what hears was told, if it has to be.
    fn told(&self) -> Option<&'static str> {
        #[cfg(feature = "recognizers")]
        return self.engines.named(self.listen())?.local()?.spoken();
        #[cfg(not(feature = "recognizers"))]
        None
    }

    /// Fetches or deletes the models a mod names: what hears in `listen`,
    /// what reads in `speak`.
    fn manage(&mut self, host: &Handle, asked: &Value, fetch: bool) {
        #[cfg(feature = "recognizers")]
        let hears = self.engines.model(asked);
        #[cfg(not(feature = "recognizers"))]
        let hears: Result<Option<Arc<Models>>, String> = Ok(None);
        let mut problem = hears.as_ref().err().cloned();
        let speak = asked.get("speak").and_then(Value::as_str);
        let voice = self.voices.iter().find(|voice| Some(&*voice.name) == speak);
        let reads = voice.and_then(|voice| voice.speaker.files());
        for models in hears.ok().flatten().into_iter().chain(reads) {
            if fetch {
                self.store.download("voice", &models);
                continue;
            }
            if let Err(error) = self.store.remove(&models) {
                problem = Some(error);
                continue;
            }
            if self.session.as_ref().is_some_and(|it| it.uses(&models)) {
                self.end(host, None);
            }
            if self
                .sampled
                .as_ref()
                .is_some_and(|it| Arc::ptr_eq(it, &models))
            {
                self.sample = None;
            }
        }
        self.error = problem;
    }

    /// What the settings page asks about servers.
    fn servers(&mut self, host: &Handle, from: &str, asked: &Value) {
        let text = |key: &str| asked.get(key).and_then(Value::as_str).map(str::to_owned);
        if let Some(address) = text("remove") {
            let next = self.choices.without(&address);
            self.removed.push(address);
            self.keep_servers(host, next);
            return;
        }
        let adding = text("add").map(|address| Adding {
            address,
            to: from.to_owned(),
            origin: host.origin(),
        });
        if self.looking {
            if let Some(adding) = adding {
                adding.tell(host, Some("Another server is being looked for"));
            }
            return;
        }
        let (add, key_env) = (text("add"), text("key_env"));
        if add.is_none() && asked.get("find").and_then(Value::as_bool) != Some(true) {
            return;
        }
        self.server_error = None;
        let (found, waker) = (Arc::clone(&self.found), host.clone());
        let spawned = thread::Builder::new()
            .name("voice-servers".into())
            .spawn(move || {
                let servers = match add {
                    Some(address) => {
                        Server::find(&address, key_env.as_deref()).map(|server| vec![server])
                    },
                    None => Some(Server::nearby())
                        .filter(|servers| !servers.is_empty())
                        .ok_or_else(|| "No speech server is running on this computer".to_owned()),
                };
                *crate::lock(&found) = Some(servers);
                waker.wake();
            });
        match spawned {
            Ok(_) => {
                self.looking = true;
                self.removed.clear();
                self.adding = adding;
            },
            Err(error) => {
                let problem = format!("Could not look: {error}");
                if let Some(adding) = adding {
                    adding.tell(host, Some(&problem));
                }
                self.server_error = Some(problem);
            },
        }
    }

    fn take_servers(&mut self, host: &Handle) {
        let Some(found) = crate::lock(&self.found).take() else {
            return;
        };
        self.looking = false;
        match found {
            Ok(mut servers) => {
                servers.retain(|server| !self.removed.iter().any(|gone| server.is(gone)));
                let next = self.choices.with_servers(servers);
                self.keep_servers(host, next);
            },
            Err(problem) => self.server_error = Some(problem),
        }
        if let Some(adding) = self.adding.take() {
            adding.tell(host, self.server_error.as_deref());
        }
    }

    fn keep_servers(&mut self, host: &Handle, next: Choices) {
        if next == self.choices {
            return;
        }
        // A conversation has its own copy of what it was started with.
        let picked = (next.listen != self.choices.listen)
            || (next.speak != self.choices.speak)
            || self.choices.asks_otherwise(&next);
        self.choices = next;
        self.server_error = self.choices.save(&self.file).err();
        if picked {
            self.end(host, None);
        }
        self.read_engines(host);
        self.check(host);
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
        let name = self.listen();
        if name.is_empty() {
            return Err("Pick what hears you in the voice settings".into());
        }
        let engine = self
            .engines
            .named(name)
            .ok_or_else(|| format!("No speech engine named `{name}`"))?;
        let checked = crate::lock(&self.checked);
        let found = checked.as_ref().map(|checked| &checked.engines[..]);
        let found = self.engines.current(found.unwrap_or_default());
        let status = found.iter().find(|status| status.name == name);
        if let Some(reason) = status.and_then(|status| status.reason.clone()) {
            return Err(reason);
        }
        Ok(engine.clone())
    }

    fn begin(&mut self, host: &Handle, from: &str, hold: bool) -> Result<(), String> {
        let engine = self.engine()?;
        let reader = if hold {
            None
        } else {
            Some(self.reader()?)
        };
        if let Some(before) = self.session.take()
            && (before.owner != from || before.origin != host.origin())
        {
            tell(host, &before, &json!({ "reply": "voice", "ended": true }));
        }
        self.sample = None;
        let waker = host.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || waker.wake());
        let mut session = Session::new(
            (from.to_owned(), host.origin()),
            engine,
            reader,
            Mouth::new(Arc::clone(&self.output))?,
            Arc::clone(&self.ear),
            Arc::clone(&wake),
        );
        if hold {
            session.press(&self.choices)?;
        }
        self.load(&session, wake)?;
        self.session = Some(session);
        Ok(())
    }

    /// A hold only needs recognition. Validate the voice when a quick
    /// release switches to hands-free, using the latest service status.
    fn start_reader(&mut self, host: &Handle) {
        let reader = match self.reader() {
            Ok(reader) => reader,
            Err(problem) => return self.end(host, Some(problem)),
        };
        if let Some(session) = &mut self.session {
            session.reader = Some(reader);
        }
    }

    /// Has the models it needs in memory before anybody has spoken.
    fn load(&self, session: &Session, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
        #[cfg(feature = "recognizers")]
        let recognizer = session.engine.local().cloned();
        #[cfg(feature = "recognizers")]
        let hears = recognizer.is_some();
        #[cfg(not(feature = "recognizers"))]
        let hears = false;
        // A held message needs no synthesis. On a quick tap Store::say
        // can load the voice on its worker when the first answer arrives.
        let reads = !session.held() && self.choices.speak.as_deref().unwrap_or(LOCAL) == LOCAL;
        if !hears && !reads {
            *crate::lock(&session.loaded) = Some(Ok(()));
            return Ok(());
        }
        let (store, loaded) = (Arc::clone(&self.store), Arc::clone(&session.loaded));
        thread::Builder::new()
            .name("voice-load".into())
            .spawn(move || {
                let mut result = Ok(());
                #[cfg(feature = "recognizers")]
                if let Some(recognizer) = recognizer {
                    result = recognizer.load();
                }
                if reads && result.is_ok() {
                    result = store.tts().map(drop);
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
        let told = self.told();
        let pause = next.pause != self.choices.pause;
        self.choices = next;
        self.error = self.choices.save(&self.file).err();
        self.speak();
        // Another engine, or language told to it, is another conversation:
        // this one ends, and says so.
        if engines || told != self.told() {
            self.end(host, None);
            return;
        }
        let reader = self
            .session
            .as_ref()
            .filter(|session| !session.held())
            .and_then(|_| self.reader().ok());
        if let Some(session) = &mut self.session {
            if let Some(reader) = reader {
                session.reader = Some(reader);
            }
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
            self.sampled = reader.speaker.files();
            mouth.say(vec![SAMPLE.to_owned()], &reader);
            Ok(mouth)
        });
        match read {
            Ok(mouth) => self.sample = Some(mouth),
            Err(problem) => self.error = Some(problem),
        }
    }

    fn publish(&mut self, host: &Handle) {
        let checked = crate::lock(&self.checked);
        let statuses = checked.as_ref();
        let found = statuses.map_or(&[][..], |checked| &checked.engines);
        let current = self.engines.current(found);
        let engines: Vec<Value> = self
            .engines
            .all
            .iter()
            .map(|engine| engine.publish(current.iter().find(|status| status.name == engine.name)))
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
            "held": session.is_some_and(Session::held),
            "finishing": session.is_some_and(Session::finishing),
            "silent": session.is_some_and(Session::silent),
            "missed": session.is_some_and(Session::missed),
            // In a few steps: each is a frame drawn.
            "level": session.map_or(0.0, |session| (session.level() * 8.0).round() / 8.0),
            "sampling": self.sample.as_ref().is_some_and(Mouth::speaking),
            "engines": engines,
            "voices": voices,
            "listen": self.listen(),
            "speak": speak,
            "voice": voice.map(|voice| self.manner(voice).voice),
            "language": self.choices.language,
            "languages": speech_engine::LANGUAGES.iter()
                .map(|(id, name)| json!({ "id": id, "name": name }))
                .collect::<Vec<_>>(),
            "speed": tenths(self.choices.speed),
            "pause": tenths(self.choices.pause),
            "interrupt": self.choices.interrupt,
            "servers": self.choices.servers.iter().map(Server::publish).collect::<Vec<_>>(),
            "finding": self.looking,
        });
        if let Some(problem) = &self.server_error {
            value["server_error"] = json!(problem);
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
        self.read_engines(host);
        let waker = host.clone();
        self.store.watch("voice", move || {
            waker.wake();
        });
        self.changes = self.store.changes();
        self.check(host);
        self.publish(host);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.session.is_some()
            || self.sample.is_some()
            || self.store.loaded()
            || self.store.downloading()
    }

    fn next_tick(&self) -> Option<Duration> {
        let busy = self.session.is_some() || self.sample.is_some() || self.store.downloading();
        (!busy).then_some(RESTING)
    }

    fn tick(&mut self, host: &Handle) {
        self.take_servers(host);
        let changes = self.store.changes();
        if changes != self.changes {
            self.changes = changes;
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
        if let Some(session) = &self.session
            && let Some(problem) = session.finished()
        {
            if let Some(text) = session.held_text() {
                tell(
                    host,
                    session,
                    &json!({ "reply": "voice", "said": text, "held": true }),
                );
            }
            self.end(host, problem.map(str::to_owned));
        }
        if self.sample.as_ref().is_some_and(|mouth| !mouth.speaking()) {
            let mouth = self.sample.take();
            self.error = mouth
                .and_then(|mouth| mouth.problem())
                .or(self.error.take());
        }
        if self.session.is_none() && self.sample.is_none() {
            self.store.rest();
        } else {
            self.store.touch();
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
            } else if let Some(asked) = message.get("download") {
                self.manage(host, asked, true);
            } else if let Some(asked) = message.get("remove") {
                self.manage(host, asked, false);
            } else if let Some(asked) = message.get("server") {
                self.servers(host, from, asked);
            } else if on("refresh") {
                // A voice may have come to a folder of them, or a model.
                self.store.look();
                self.read_engines(host);
                self.check(host);
            }
        }
        if self.talkers.allows(from) {
            if on("start") {
                let begun = self.begin(host, from, on("hold"));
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
                } else if on("release") {
                    session.release();
                    if !session.held() && session.reader.is_none() {
                        self.start_reader(host);
                    }
                } else if on("finish") {
                    session.finish();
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
        self.store.stop_downloads("voice");
        self.store.unload();
    }
}

/// As JSON shows it: 0.9, not 0.8999999761581421.
fn tenths(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

/// An address someone asked to add, and who.
struct Adding {
    address: String,
    to: String,
    origin: Origin,
}

impl Adding {
    fn tell(self, host: &Handle, problem: Option<&str>) {
        let answer = json!({
            "reply": "voice", "action": "server", "add": self.address,
            "ok": problem.is_none(), "error": problem,
        });
        if let Ok(data) = from_json(&answer) {
            host.send_to_origin(self.origin, &self.to, data);
        }
    }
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
