//! Without settings, Folio's mods share app.library. With readers, deliver
//! snapshots directly to the exact mod instance and window that asked.

use {
    moonframe_core::Data,
    moonframe_providers::{Handle, Origin, from_json},
    serde_json::Value,
    std::collections::BTreeSet,
};

#[derive(Default)]
pub(super) struct Access {
    readers: Option<BTreeSet<String>>,
    writers: Option<BTreeSet<String>>,
    watching: BTreeSet<(Origin, String)>,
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
            watching: BTreeSet::new(),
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

    pub(super) fn watch(&mut self, host: &Handle, from: &str) {
        self.watching.insert((host.origin(), from.to_owned()));
    }

    pub(super) fn publish(&self, host: &Handle, library: &Value) {
        if !self.private() {
            host.publish_json(library);
            return;
        }
        match from_json(library) {
            Ok(data) => self.send(host, Data::map([("library", data)])),
            Err(problem) => self.error(host, &problem.to_string()),
        }
    }

    fn send(&self, host: &Handle, msg: Data) {
        for (origin, name) in &self.watching {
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
