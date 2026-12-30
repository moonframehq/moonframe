//! The engines that turn a take into text, as `[settings.engines]` names
//! them, and those the app answers itself (`host`). Each is a kind with its
//! own module; adding one means a variant here and a `check` and
//! `transcribe` of its own, and `words` if it gives each word's times (the
//! `words` provider's media files).

// keep-sorted start
#[cfg_attr(not(target_os = "macos"), path = "engine/apple_left_out.rs")]
mod apple;
mod command;
mod host;
mod remote;
mod sherpa;
// keep-sorted end

pub use host::{HostEngine, SpeechEngine};
#[cfg(feature = "talk")]
pub(crate) use {
    command::{check as check_program, resolve},
    remote::{key, variable},
};

#[cfg(feature = "recognizers")]
use crate::local::{Models, Recognizer, Store};
use {
    crate::words::Word,
    moonframe_core::Data,
    moonframe_providers::to_json,
    serde_json::{Value, json},
    std::{
        path::Path,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// Set when the user cancels, so a slow engine stops waiting.
#[derive(Clone, Default)]
pub struct Cancel(Arc<Cancellation>);

#[derive(Default)]
struct Cancellation {
    stopped: AtomicBool,
    /// Each take has its own agent, so shutdown interrupts only its I/O.
    http: Mutex<Option<ureq::Agent>>,
}

impl Cancel {
    /// Throws the take away: a running engine stops waiting, and a request
    /// under way is shut down.
    pub fn set(&self) {
        self.0.stopped.store(true, Ordering::SeqCst);
        let agent = crate::lock(&self.0.http).take();
        if let Some(agent) = agent {
            agent.shutdown();
        }
    }

    /// The take was thrown away: stop waiting, the answer is not read.
    pub fn is_set(&self) -> bool {
        self.0.stopped.load(Ordering::SeqCst)
    }

    /// What says so, for an engine that looks at it itself.
    #[cfg(feature = "talk")]
    pub(crate) fn flag(&self) -> &AtomicBool {
        &self.0.stopped
    }

    /// Register before making a request, including when cancellation won
    /// the race with the worker starting. `set` and registration serialize.
    pub(crate) fn http(&self, agent: &ureq::Agent) -> Result<(), String> {
        let mut held = crate::lock(&self.0.http);
        if self.is_set() {
            agent.clone().shutdown();
            return Err("Cancelled".into());
        }
        *held = Some(agent.clone());
        Ok(())
    }
}

#[derive(Clone, Debug)]
enum Kind {
    Apple {
        language: Option<String>,
    },
    Command(command::Command),
    /// The app's own, in its Rust.
    Host(HostEngine),
    /// A model that runs here, once the user has it fetched.
    #[cfg(feature = "recognizers")]
    Local(Recognizer),
    Remote(remote::Remote),
    Sherpa(sherpa::Sherpa),
}

#[derive(Clone, Debug)]
pub(crate) struct Engine {
    pub(crate) name: String,
    title: String,
    kind: Kind,
}

/// What a media file's words are asked with, besides its audio.
pub(crate) struct FileRequest<'a> {
    /// A locale or language code; the engine's own, or found, without.
    pub(crate) language: Option<&'a str>,
    /// How long the audio is.
    pub(crate) seconds: f64,
    pub(crate) cancel: &'a Cancel,
    /// How far along it is, from 0 to 1, when the engine says.
    pub(crate) progress: &'a (dyn Fn(f32) + Sync),
}

/// Whether an engine can run now, and if not, what the user can do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Status {
    pub(crate) name: String,
    pub(crate) ready: bool,
    pub(crate) reason: Option<String>,
}

/// Where the app's own models are; nothing in a build with none.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    #[cfg(feature = "recognizers")]
    pub(crate) store: Arc<Store>,
}

impl Place {
    pub(crate) fn shared() -> Self {
        Self {
            #[cfg(feature = "recognizers")]
            store: Store::shared(),
        }
    }
}

impl Engine {
    #[cfg_attr(not(feature = "recognizers"), allow(unused_variables))]
    fn read(name: &str, value: &Value, place: &Place) -> Result<Self, String> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let kind = match text("kind").as_deref() {
            Some("apple") => Kind::Apple {
                language: text("language"),
            },
            Some("command") => Kind::Command(command::Command::read(value)?),
            Some("remote") => Kind::Remote(remote::Remote::read(value)?),
            Some("sherpa") => Kind::Sherpa(sherpa::Sherpa::read(value)?),
            Some(other) => {
                #[cfg(feature = "recognizers")]
                if let Some(found) = Recognizer::read(other, value, &place.store) {
                    return Ok(Self {
                        name: name.to_owned(),
                        title: text("title").unwrap_or_else(|| name.to_owned()),
                        kind: Kind::Local(found?),
                    });
                }
                return Err(match other {
                    "parakeet" | "tinyasr" => format!("this build leaves out `{other}`"),
                    _ => format!("unknown kind `{other}`"),
                });
            },
            None => return Err("needs a `kind`".into()),
        };
        Ok(Self {
            name: name.to_owned(),
            title: text("title").unwrap_or_else(|| name.to_owned()),
            kind,
        })
    }

    fn host(host: &HostEngine) -> Self {
        Self {
            name: host.name.clone(),
            title: host.title.clone(),
            kind: Kind::Host(host.clone()),
        }
    }

    /// Whether this engine sends the user's voice off the machine.
    fn remote(&self) -> bool {
        match &self.kind {
            Kind::Remote(remote) => !remote.on_this_computer(),
            Kind::Host(host) => host.engine.remote(),
            Kind::Apple { .. } | Kind::Command(_) | Kind::Sherpa(_) => false,
            #[cfg(feature = "recognizers")]
            Kind::Local(_) => false,
        }
    }

    /// The model it runs here, if that is what it is.
    #[cfg(feature = "recognizers")]
    pub(crate) fn local(&self) -> Option<&Recognizer> {
        match &self.kind {
            Kind::Local(local) => Some(local),
            _ => None,
        }
    }

    fn kind_name(&self) -> &'static str {
        match &self.kind {
            Kind::Apple { .. } => "apple",
            Kind::Command(_) => "command",
            Kind::Host(_) => "host",
            #[cfg(feature = "recognizers")]
            Kind::Local(local) => local.kind(),
            Kind::Remote(_) => "remote",
            Kind::Sherpa(_) => "sherpa",
        }
    }

    /// May take a moment: it can ask the login shell for a key.
    pub(crate) fn check(&self) -> Status {
        let problem = match &self.kind {
            Kind::Apple { language } => apple::check(language.as_deref()),
            Kind::Command(command) => command.check(),
            Kind::Host(host) => host.engine.status().err(),
            #[cfg(feature = "recognizers")]
            Kind::Local(local) => local.check(),
            Kind::Remote(remote) => remote.check(),
            Kind::Sherpa(sherpa) => sherpa.check(),
        };
        Status {
            name: self.name.clone(),
            ready: problem.is_none(),
            reason: problem,
        }
    }

    /// The words in the WAV file at `file`.
    pub(crate) fn transcribe(&self, file: &Path, cancel: &Cancel) -> Result<String, String> {
        if cancel.is_set() {
            return Err("Cancelled".into());
        }
        let text = match &self.kind {
            Kind::Apple { language } => apple::transcribe(file, language.as_deref(), cancel),
            Kind::Command(command) => command.transcribe(file, cancel),
            Kind::Host(host) => host.engine.transcribe(file, cancel),
            #[cfg(feature = "recognizers")]
            Kind::Local(local) => local.transcribe(file, cancel),
            Kind::Remote(remote) => remote.transcribe(file, cancel),
            Kind::Sherpa(sherpa) => sherpa.transcribe(file, cancel),
        }?;
        Ok(text.trim().to_owned())
    }

    /// Whether it can give a media file's words now. A remote one never
    /// does: a whole recording does not leave the machine.
    pub(crate) fn check_words(&self) -> Status {
        let problem = match &self.kind {
            Kind::Apple { language } => apple::check(language.as_deref()),
            Kind::Command(command) => command.check_words(),
            #[cfg(feature = "recognizers")]
            Kind::Local(_) => Some(format!("{} does not read media files yet", self.title)),
            Kind::Host(_) | Kind::Remote(_) | Kind::Sherpa(_) => Some(format!(
                "{} gives text without each word's times",
                self.title
            )),
        };
        Status {
            name: self.name.clone(),
            ready: problem.is_none(),
            reason: problem,
        }
    }

    /// The words in the 16 kHz mono WAV file at `file`, each with its
    /// times in seconds of it.
    pub(crate) fn words(&self, file: &Path, request: &FileRequest) -> Result<Vec<Word>, String> {
        if request.cancel.is_set() {
            return Err("Cancelled".into());
        }
        match &self.kind {
            Kind::Apple { language } => {
                apple::words(file, request.language.or(language.as_deref()), request)
            },
            Kind::Command(command) => command.words(file, request),
            #[cfg(feature = "recognizers")]
            Kind::Local(_) => Err(self.check_words().reason.unwrap_or_default()),
            Kind::Host(_) | Kind::Remote(_) | Kind::Sherpa(_) => {
                Err(self.check_words().reason.unwrap_or_default())
            },
        }
    }

    pub(crate) fn publish(&self, status: Option<&Status>) -> Value {
        #[allow(unused_mut)]
        let mut value = json!({
            "name": self.name,
            "title": self.title,
            "kind": self.kind_name(),
            "remote": self.remote(),
            "ready": status.is_some_and(|status| status.ready),
            "reason": status.and_then(|status| status.reason.clone()),
        });
        #[cfg(feature = "recognizers")]
        if let Kind::Local(local) = &self.kind {
            local.publish(&mut value);
        }
        value
    }
}

/// What provider.toml says about engines, and the app's own.
#[derive(Clone, Debug, Default)]
pub(crate) struct Engines {
    pub(crate) all: Vec<Engine>,
    /// The engines a start without `engine` may use, best first: the app's
    /// own that `prefer` does not name, then `prefer`. Never filled in by
    /// itself from the settings: sending the voice elsewhere is the user's
    /// call, or the app's.
    prefer: Vec<String>,
    /// Entries that could not be read, for the log.
    pub(crate) problems: Vec<String>,
}

impl Engines {
    #[cfg(test)]
    pub(crate) fn read(settings: &Data) -> Self {
        Self::read_with(settings, &[], &Place::shared())
    }

    /// The settings' engines and the app's own `hosts` (the last of two
    /// with one name standing); a settings entry with the name of one of
    /// the app's is left out.
    pub(crate) fn read_with(settings: &Data, hosts: &[HostEngine], place: &Place) -> Self {
        let settings = to_json(settings);
        let mut engines = Self::default();
        let hosts: Vec<&HostEngine> = hosts
            .iter()
            .enumerate()
            .filter(|(index, host)| {
                !hosts[index + 1..]
                    .iter()
                    .any(|later| later.name == host.name)
            })
            .map(|(_, host)| host)
            .collect();
        engines
            .all
            .extend(hosts.iter().map(|host| Engine::host(host)));
        if let Some(table) = settings.get("engines").and_then(Value::as_object) {
            for (name, value) in table {
                if hosts.iter().any(|host| host.name == *name) {
                    engines
                        .problems
                        .push(format!("engine {name}: the app has its own by that name"));
                    continue;
                }
                match Engine::read(name, value, place) {
                    Ok(engine) => engines.all.push(engine),
                    Err(problem) => engines.problems.push(format!("engine {name}: {problem}")),
                }
            }
        }
        let preferred: Vec<String> = settings
            .get("prefer")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let unnamed: Vec<String> = hosts
            .iter()
            .map(|host| host.name.clone())
            .filter(|name| !preferred.contains(name))
            .collect();
        engines.prefer = unnamed.into_iter().chain(preferred).collect();
        engines
    }

    /// The one used until the user picks, never one of `added`, theirs to
    /// pick: the first of `prefer`, then of the models that run here, then
    /// of those that keep the voice on this computer.
    #[cfg(feature = "talk")]
    pub(crate) fn first(&self, added: &[String]) -> Option<&Engine> {
        let ours = |engine: &&Engine| !added.contains(&engine.name);
        let mut preferred = self.prefer.iter().filter_map(|name| self.named(name));
        preferred
            .find(ours)
            .or_else(|| self.here())
            .or_else(|| self.all.iter().filter(ours).find(|engine| !engine.remote()))
    }

    /// The first of the models that run here, those in `prefer` before.
    #[cfg(feature = "talk")]
    pub(crate) fn here(&self) -> Option<&Engine> {
        #[cfg(feature = "recognizers")]
        {
            let preferred = self.prefer.iter().filter_map(|name| self.named(name));
            preferred
                .chain(&self.all)
                .find(|engine| engine.local().is_some())
        }
        #[cfg(not(feature = "recognizers"))]
        None
    }

    pub(crate) fn named(&self, name: &str) -> Option<&Engine> {
        self.all.iter().find(|engine| engine.name == name)
    }

    /// What the last look `found`, with how it is now of each model that runs
    /// here: that takes no asking, and changes as one is fetched.
    pub(crate) fn current(&self, found: &[Status]) -> Vec<Status> {
        self.all
            .iter()
            .filter_map(|engine| {
                #[cfg(feature = "recognizers")]
                if engine.local().is_some() {
                    return Some(engine.check());
                }
                found
                    .iter()
                    .find(|status| status.name == engine.name)
                    .cloned()
            })
            .collect()
    }

    /// Has those that must be told hear the first of `languages` they have,
    /// codes or locales, or their usual one. The names of those that have none
    /// of them.
    #[cfg(feature = "recognizers")]
    pub(crate) fn speak(&mut self, languages: &[&str]) -> Vec<String> {
        let mut deaf = Vec::new();
        for engine in &mut self.all {
            if let Kind::Local(local) = &mut engine.kind
                && !local.speak(languages)
            {
                deaf.push(engine.name.clone());
            }
        }
        deaf
    }

    /// Adds Parakeet as `name`, for a user who picked it when it needed no
    /// entry in the settings.
    #[cfg(all(feature = "parakeet", feature = "talk"))]
    pub(crate) fn add_parakeet(&mut self, name: &str, place: &Place) {
        let value = json!({ "kind": "parakeet", "title": "Parakeet (on this computer)" });
        self.all.extend(Engine::read(name, &value, place));
    }

    /// The model a mod names: that of the engine in `listen`, for `language`
    /// when it hears one at a time. None without a name.
    #[cfg(feature = "recognizers")]
    pub(crate) fn model(&self, asked: &Value) -> Result<Option<Arc<Models>>, String> {
        let text = |key: &str| asked.get(key).and_then(Value::as_str);
        let Some(name) = text("listen") else {
            return Ok(None);
        };
        let mut local = self
            .named(name)
            .and_then(Engine::local)
            .cloned()
            .ok_or_else(|| format!("`{name}` has no model to download"))?;
        if let Some(language) = text("language")
            && !local.speak(&[language])
        {
            return Err(does_not_hear(name, language));
        }
        Ok(Some(local.files()))
    }

    /// The first preferred engine that is ready.
    pub(crate) fn default_engine(&self, statuses: &[Status]) -> Option<&Engine> {
        self.prefer
            .iter()
            .filter(|name| {
                statuses
                    .iter()
                    .any(|status| status.ready && status.name == **name)
            })
            .find_map(|name| self.named(name))
    }
}

#[cfg(feature = "recognizers")]
pub(crate) fn does_not_hear(name: &str, language: &str) -> String {
    format!("`{name}` does not hear `{language}`")
}

/// `~/x` under the home folder; anything else as it is.
pub(crate) fn expand(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => path.to_owned(),
    }
}
