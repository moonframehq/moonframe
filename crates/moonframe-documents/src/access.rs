//! Without settings, Folio's mods share app.library. With readers, deliver
//! snapshots directly to the exact mod instance and window that asked.

use {
    moonframe_core::Data,
    moonframe_providers::{Handle, Origin, from_json},
    serde_json::Value,
    std::collections::{BTreeMap, BTreeSet},
};

#[derive(Default)]
pub(super) struct Access {
    readers: Option<BTreeSet<String>>,
    writers: Option<BTreeSet<String>>,
    watching: BTreeMap<(Origin, String), u64>,
    generation: u64,
}

impl Access {
    pub(super) fn new(settings: &Data) -> Self {
        // An empty or malformed list grants nobody access.
        let names = |key| {
            settings.get(key).map(|list| {
                let Data::List(names) = list else {
                    return BTreeSet::new();
                };
                names
                    .iter()
                    .filter_map(Data::as_str)
                    .map(str::to_owned)
                    .collect()
            })
        };
        Self {
            readers: names("readers"),
            writers: names("writers"),
            ..Self::default()
        }
    }

    pub(super) fn private(&self) -> bool {
        self.readers.is_some()
    }

    pub(super) fn may_read(&self, from: &str) -> bool {
        self.readers
            .as_ref()
            .is_none_or(|names| names.contains(from))
    }

    pub(super) fn may_write(&self, from: &str) -> bool {
        self.may_read(from)
            && self
                .writers
                .as_ref()
                .is_none_or(|names| names.contains(from))
    }

    pub(super) fn watch(&mut self, origin: Origin, from: &str) {
        self.watching
            .entry((origin, from.to_owned()))
            .or_insert(self.generation);
    }

    pub(super) fn idle(&self) -> bool {
        self.private() && self.watching.is_empty()
    }

    pub(super) fn unwatch(&mut self, origin: Origin, from: &str) {
        let reader = from
            .strip_suffix("/documents-presence#screen")
            .unwrap_or(from);
        self.watching
            .retain(|(window, name), _| *window != origin || (!from.is_empty() && name != reader));
        // A remount must never accept a delayed edit from the previous field.
        self.generation += 1;
    }

    /// Keep the writer's editor and undo history stable across its own saves.
    /// Other editors must reopen on the next snapshot, and queued saves
    /// from their old fields must stop working immediately, before debounce.
    pub(super) fn edited(&mut self, origin: Origin, from: &str) {
        self.generation += 1;
        for ((window, name), generation) in &mut self.watching {
            if *window != origin || name != from {
                *generation = self.generation;
            }
        }
    }

    pub(super) fn opening(&self, origin: Origin, from: &str, opened: &str) -> Option<String> {
        let generation = self.watching.get(&(origin, from.to_owned()))?;
        Some(format!("{opened}:{generation}"))
    }

    pub(super) fn publish(&self, host: &Handle, mut library: Value) {
        if !self.private() {
            host.publish_json(&library);
            return;
        }
        let opened = library["current"]["opened"].as_str().map(str::to_owned);
        for ((origin, name), generation) in &self.watching {
            if let Some(opened) = &opened {
                library["current"]["opened"] = format!("{opened}:{generation}").into();
            }
            let msg = match from_json(&library) {
                Ok(data) => Data::map([("library", data)]),
                Err(problem) => Data::map([("library_error", problem.to_string().into())]),
            };
            host.send_to_origin(*origin, name, msg);
        }
    }

    fn send(&self, host: &Handle, msg: Data) {
        for (origin, name) in self.watching.keys() {
            host.send_to_origin(*origin, name, msg.clone());
        }
    }

    pub(super) fn error(&self, host: &Handle, problem: &str) {
        if self.private() {
            self.send(host, Data::map([("library_error", problem.into())]));
            return;
        }
        host.fail(problem.to_owned());
    }
}
