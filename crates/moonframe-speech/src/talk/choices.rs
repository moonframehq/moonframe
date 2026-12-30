//! What the user picked, kept in a file of the app's: which engine hears
//! them, which voice answers, and how.

use {
    super::servers::Server,
    serde::{Deserialize, Serialize},
    serde_json::Value,
    std::{collections::BTreeMap, io::Write as _, path::Path},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Choices {
    /// The engine that hears; none until the user first picks.
    pub(super) listen: Option<String>,
    /// The entry of `[settings.voices]` that reads.
    pub(super) speak: Option<String>,
    /// By such entry, the voice of it.
    pub(super) voices: BTreeMap<String, String>,
    /// What the user speaks, for an engine that must be told; what they are
    /// answered in until they pick.
    pub(super) hears: Option<String>,
    /// What answers are written and read in.
    pub(super) language: String,
    pub(super) speed: f32,
    /// Seconds of quiet that end what was said.
    pub(super) pause: f32,
    /// Listens while it reads too, to be talked over: with headphones, as
    /// it would hear itself.
    pub(super) interrupt: bool,
    /// The speech servers the user added.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) servers: Vec<Server>,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            listen: None,
            speak: None,
            voices: BTreeMap::new(),
            hears: None,
            language: "en".into(),
            speed: 1.0,
            pause: 0.9,
            interrupt: false,
            servers: Vec::new(),
        }
    }
}

impl Choices {
    /// Those kept at `path`; the defaults without a file that reads.
    pub(super) fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .unwrap_or_default()
            .bounded()
    }

    pub(super) fn save(&self, path: &Path) -> Result<(), String> {
        let folder = path.parent().unwrap_or(Path::new("."));
        let written = std::fs::create_dir_all(folder).and_then(|()| {
            let mut file = tempfile::NamedTempFile::new_in(folder)?;
            file.write_all(&serde_json::to_vec_pretty(self)?)?;
            file.persist(path)?;
            Ok(())
        });
        written.map_err(|error| format!("Could not keep your voice settings: {error}"))
    }

    /// Without the server at `address`, nor what was picked of it.
    pub(super) fn without(&self, address: &str) -> Self {
        let mut next = self.clone();
        let (gone, left) = (next.servers)
            .into_iter()
            .partition(|one: &Server| one.is(address));
        next.servers = left;
        let gone: Vec<Server> = gone;
        let has = |name: &String| gone.iter().any(|one| one.has(name));
        next.listen = next.listen.filter(|name| !has(name));
        next.speak = next.speak.filter(|name| !has(name));
        next.voices.retain(|name, _| !has(name));
        next
    }

    /// With the servers `found`, each in place of what was known of it, and
    /// without what was picked of one that no longer has it.
    pub(super) fn with_servers(&self, found: Vec<Server>) -> Self {
        let mut next = self.clone();
        for server in found {
            (next.listen).take_if(|name| server.has(name) && !server.hears_with(name));
            (next.speak).take_if(|name| server.has(name) && !server.reads_with(name));
            match next.servers.iter_mut().find(|known| known.same(&server)) {
                Some(known) => *known = server.in_place_of(known),
                None => next.servers.push(server),
            }
        }
        next
    }

    /// Whether a server picked here is asked another way in `next`, such as
    /// with another key.
    pub(super) fn asks_otherwise(&self, next: &Self) -> bool {
        let picked = |server: &&Server| {
            let names = [&self.listen, &self.speak];
            (names.into_iter().flatten()).any(|name| server.has(name))
        };
        (self.servers.iter().filter(picked)).any(|server| {
            let now = next.servers.iter().find(|one| one.same(server));
            now.is_none_or(|now| !now.asked_as(server))
        })
    }

    fn bounded(mut self) -> Self {
        self.speed = self.speed.clamp(0.5, 2.0);
        self.pause = self.pause.clamp(0.3, 3.0);
        self
    }

    /// With what `change` names picked instead.
    pub(super) fn with(&self, change: &Value) -> Self {
        let mut next = self.clone();
        let text = |key: &str| change.get(key).and_then(Value::as_str).map(str::to_owned);
        let number = |key: &str| {
            change
                .get(key)
                .and_then(Value::as_f64)
                .map(|value| value as f32)
        };
        next.listen = text("listen").or(next.listen);
        next.speak = text("speak").or(next.speak);
        if let (Some(voice), Some(speak)) = (text("voice"), next.speak.clone()) {
            next.voices.insert(speak, voice);
        }
        next.hears = text("hears").or(next.hears);
        next.language = text("language").unwrap_or(next.language);
        next.speed = number("speed").unwrap_or(next.speed);
        next.pause = number("pause").unwrap_or(next.pause);
        next.interrupt = change
            .get("interrupt")
            .and_then(Value::as_bool)
            .unwrap_or(next.interrupt);
        next.bounded()
    }
}
