//! Maps kept apart, each for the one mod instance that asked and in the window
//! it asked from. Without `[settings] readers` there is one map, published to
//! every mod, as Cabinet has it. An app whose windows are written by agents
//! names its readers instead: what is on the user's disk goes only to the mod
//! that shows it to them, and `app.diskmap = { available = true }`, no more.
//!
//! - `{ look = "<path>", focus?, groups?, reclaimable?, metric?, max_depth?,
//!   viewport? }` measures a folder (`~` is the home folder; a file stands for
//!   the one it is in). The mod hears `{ map = <as app.diskmap> }`, then and as anything in it
//!   changes, or `{ missing = "<path>" }`.
//! - While one is open it takes what looks around it (`LOOKS`), and
//!   `{ reveal = "<path>" }`, which shows something inside it in the system's
//!   file browser.
//! - `{ map = false }` says this one was closed for others, opened since:
//!   `look` opens it again.
//!
//! Such a mod should be `guarded` and offer agents nothing, so whoever places
//! it learns nothing.

use {
    crate::Provider,
    moonframe_core::Data,
    moonframe_providers::{Event, Handle, Mods, Native, Origin, to_json},
    serde_json::Value,
    std::{
        path::{Path, PathBuf},
        sync::Arc,
    },
};

/// Open at once, the last used first: nobody says when a mod is gone, and
/// each holds every file it counted.
const MOST: usize = 3;

/// What a mod may ask of the map it has open.
const LOOKS: &[&str] = &[
    // keep-sorted start
    "cancel",
    "focus",
    "max_depth",
    "metric",
    "rescan",
    "viewport",
    // keep-sorted end
];

struct Session {
    origin: Origin,
    from: String,
    map: Provider,
    host: Handle,
}

/// The `diskmap` provider: one map for everyone, or one for each reader.
#[derive(Default)]
pub(crate) struct Maps {
    /// Shows a path in the system's file browser, without opening it.
    reveal: Option<fn(&Path)>,
    /// `None` while everyone shares `shared`.
    readers: Option<Mods>,
    /// The map everyone sees; with readers, only its settings and scanner are
    /// used, as they share one cache.
    shared: Provider,
    /// The last used first.
    open: Vec<Session>,
}

impl Maps {
    pub(crate) fn new(reveal: Option<fn(&Path)>) -> Self {
        Self {
            reveal,
            ..Self::default()
        }
    }

    fn look(&mut self, host: &Handle, from: &str, asked: &str, message: &Value) {
        let Some(root) = place(asked) else {
            host.send(from, Data::map([("missing", asked.into())]));
            return;
        };
        let origin = host.origin();
        let (to, sender) = (from.to_owned(), host.clone());
        let local = Handle::new(
            host.name(),
            host.dir(),
            Data::Nil,
            Arc::new(move |event| {
                if let Event::Published { data, .. } = event {
                    sender.send_to_origin(origin, &to, Data::map([("map", data)]));
                }
            }),
        );
        // One that can't be opened is tried again, and told of, by the map.
        let mut map = Provider::default();
        map.scanner = self.shared.ensure_scanner().ok().cloned();
        map.storage_mode.clone_from(&self.shared.storage_mode);
        // How to show it comes first, so it is not laid out twice.
        map.apply_message(&only(message, &[
            "groups",
            "max_depth",
            "metric",
            "reclaimable",
            "viewport",
        ]));
        map.start_scan(root, false);
        map.focus_later = message
            .get("focus")
            .and_then(Value::as_str)
            .map(PathBuf::from);
        map.settle_focus();
        map.publish(&local);
        self.open.insert(0, Session {
            origin,
            from: from.to_owned(),
            map,
            host: local,
        });
        for closed in self.open.drain(MOST.min(self.open.len())..) {
            let told = Data::map([("map", false.into())]);
            host.send_to_origin(closed.origin, &closed.from, told);
        }
    }
}

impl Native for Maps {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        if host.settings().get("readers").is_none() {
            return self.shared.start(host);
        }
        self.readers = Some(Mods::from_settings(host.settings(), "readers"));
        self.shared.configure(host.settings());
        host.publish(Data::map([("available", true.into())]));
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.shared.active.is_some() || self.open.iter().any(|open| open.map.active.is_some())
    }

    fn tick(&mut self, host: &Handle) {
        if self.readers.is_none() {
            self.shared.tick(host);
            return;
        }
        for session in &mut self.open {
            session.map.tick(&session.host);
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let Some(readers) = &self.readers else {
            self.shared.receive(host, from, message);
            return;
        };
        let origin = host.origin();
        if from.is_empty() {
            if message.get("closed").and_then(Data::as_bool) == Some(true) {
                self.open.retain(|session| session.origin != origin);
            }
            return;
        }
        // An instance of the mod itself, never one drawn inside another.
        let name = from.split('#').next().unwrap_or(from);
        if from.contains('/') || !readers.allows(name) {
            return;
        }
        let message = to_json(&message);
        let at = self
            .open
            .iter()
            .position(|session| session.origin == origin && session.from == from);
        if let Some(asked) = message.get("look").and_then(Value::as_str) {
            if let Some(at) = at {
                self.open.remove(at);
            }
            self.look(host, from, asked, &message);
            return;
        }
        let Some(at) = at else {
            host.send(from, Data::map([("map", false.into())]));
            return;
        };
        // The last used is the last to be closed.
        self.open[..=at].rotate_right(1);
        let session = &mut self.open[0];
        if let Some(path) = message.get("reveal").and_then(Value::as_str) {
            let path = PathBuf::from(path);
            let inside = (session.map.root.as_ref()).is_some_and(|root| path.starts_with(root));
            if let Some(reveal) = self.reveal.filter(|_| inside) {
                // Its own thread, as it waits for the command to end.
                std::thread::spawn(move || reveal(&path));
            }
            return;
        }
        if session.map.apply_message(&only(&message, LOOKS)) {
            session.map.publish(&session.host);
        }
    }
}

/// The fields of `message` named in `keys`.
fn only(message: &Value, keys: &[&str]) -> Value {
    let fields = message.as_object().into_iter().flatten();
    fields
        .filter(|(key, _)| keys.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// The folder to measure for `asked`, where its links lead.
fn place(asked: &str) -> Option<PathBuf> {
    let asked = asked.trim();
    let path = match asked.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
            Path::new(&home).join(rest.trim_start_matches('/'))
        },
        _ => PathBuf::from(asked),
    };
    if !path.is_absolute() {
        return None;
    }
    let path = path.canonicalize().ok()?;
    if path.is_dir() {
        return Some(path);
    }
    path.parent().map(Path::to_path_buf)
}

#[cfg(test)]
#[path = "maps_bench.rs"]
mod bench;
#[cfg(test)]
#[path = "maps_tests.rs"]
mod tests;
