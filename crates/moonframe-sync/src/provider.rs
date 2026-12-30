//! The `shared` native provider: each mod's shared documents as
//! `app.shared[<mod>][<name>]`, changed by messages to `provider:shared`.
//!
//! A mod reads its documents like state, and changes them only by sending,
//! so every change is a CRDT operation that merges with other people's:
//!
//! - `{ doc, set = path, value }`: a key or a list's item; nil removes a key.
//! - `{ doc, insert = path, value, at? }`: into a list, at `at` or last.
//! - `{ doc, move = path, from, to }`: within a list.
//! - `{ doc, remove = path }`: a key or a list's item.
//!
//! `doc` is a name of 1 to 64 of a-z, 0-9, '-' and '_'. A path is a list of
//! keys and 1-based positions from the document's root, or from a table's
//! `_id`, which every table is published with: `{ item._id, "done" }` still
//! names the row a person clicked after someone else moved it. With `id`, the
//! mod hears `{ reply = id, ok, error? }`.
//!
//! A mod in `[settings] managers` (Simple's shell) may send `{ forget =
//! "<mod>" }` to remove all of that mod's documents, as a chat whose window
//! it was is deleted; it hears `{ reply = id, ok, removed }` with `id`.
//!
//! A mod writes only its own documents (a component's count as its mod's).
//! Every mod reads all of them, as it reads every provider's data, and a
//! received window, which reads no `app` data, reads none. Only the native
//! host can authorize an editor for an existing document, via [`editing::Invitations::invite`].

use {
    crate::{DocId, Document, Error, Events, Limits, Syncer},
    moonframe_core::{Data, chat_window},
    moonframe_providers::{Handle, Mods, Native, owner},
    std::{collections::BTreeMap, fmt::Write as _, path::PathBuf},
};

pub mod editing;
mod path;

pub(crate) use path::{json_size, replaced_json_size};
#[cfg(test)]
mod tests;

/// A mod's name, as kept in a document's file name: at most this long.
const OWNER_BYTES: usize = 64;

/// The provider, keeping documents in the app's state folder, a folder for
/// each profile, as profiles keep their state apart.
pub fn native() -> Box<dyn Native> {
    let folder = match moonframe_providers::profile() {
        Some(profile) => format!("shared-{profile}"),
        None => "shared".to_owned(),
    };
    native_in(moonframe_packages::paths::state_dir().join(folder))
}

/// The provider, keeping documents in `dir`: for tests, and for an app that
/// keeps them elsewhere.
pub fn native_in(dir: PathBuf) -> Box<dyn Native> {
    Box::new(Shared::new(dir))
}

/// Like [`native_in`], with an owner handle that can invite editors once
/// the provider has started. Never expose it through a provider message.
pub fn native_with_editing(dir: PathBuf) -> (Box<dyn Native>, editing::Invitations) {
    let shared = Shared::new(dir);
    let invitations = shared.invitations.clone();
    (Box::new(shared), invitations)
}

struct Shared {
    invitations: editing::Invitations,
    dir: PathBuf,
    syncer: Option<Syncer>,
    /// Who may remove another mod's documents.
    managers: Mods,
}

impl Shared {
    fn new(dir: PathBuf) -> Self {
        Self {
            invitations: editing::Invitations::default(),
            dir,
            syncer: None,
            managers: Mods::default(),
        }
    }
}

impl Native for Shared {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.managers = Mods::from_settings(host.settings(), "managers");
        host.publish(Data::Map(BTreeMap::new()));
        let publisher = Publisher {
            host: host.clone(),
            docs: BTreeMap::new(),
        };
        let syncer = Syncer::start(self.dir.clone(), Limits::default(), publisher)
            .map_err(|e| e.to_string())?;
        for id in Syncer::saved(&self.dir).map_err(|e| e.to_string())? {
            syncer.open(id).map_err(|e| e.to_string())?;
        }
        self.invitations.start(&syncer);
        self.syncer = Some(syncer);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let reply = field(&message, "id").cloned();
        if let Some(forget) = field(&message, "forget") {
            let Data::String(owner) = forget else {
                return answer(host, from, reply, Err("`forget` names a mod".to_owned()));
            };
            return self.forget(host, from, owner, reply);
        }
        let edit =
            Edit::read(&message).and_then(|edit| Ok((doc_id(writer(from), &edit.doc)?, edit)));
        let ((id, edit), Some(syncer)) = (
            match edit {
                Ok(edit) => edit,
                Err(error) => return answer(host, from, reply, Err(error)),
            },
            &self.syncer,
        ) else {
            return answer(host, from, reply, Err("not started".to_owned()));
        };
        // Answered from the sync thread, to the window that asked.
        let (later, origin, to) = (host.clone(), host.origin(), from.to_owned());
        let asked = reply.clone();
        let sent = syncer.edit(id, move |document: Result<&Document, &Error>| {
            let outcome = document
                .map_err(|error| format!("the document could not be read: {error}"))
                .and_then(|document| edit.apply(document));
            if let Some(answer) = answer_data(&to, asked, outcome) {
                later.send_to_origin(origin, &to, answer);
            }
        });
        if let Err(error) = sent {
            answer(host, from, reply, Err(error.to_string()));
        }
    }
}

impl Shared {
    /// Removes every document of the mod `owner`, for a manager, answering
    /// `{ reply, ok, removed }` once they are gone.
    fn forget(&self, host: &Handle, from: &str, owner: &str, reply: Option<Data>) {
        if !self.managers.allows(from) {
            let refused = "only the app's own managers may remove another mod's documents";
            return answer(host, from, reply, Err(refused.to_owned()));
        }
        let Some(syncer) = &self.syncer else {
            return answer(host, from, reply, Err("not started".to_owned()));
        };
        let (later, origin, to) = (host.clone(), host.origin(), from.to_owned());
        let (owner, asked) = (owner.to_owned(), reply.clone());
        let sent = syncer.remove(
            // Its instances' too, and a chat window's kept before it wrote
            // its chat's.
            move |id| {
                names(id).is_some_and(|(of, _)| {
                    of.strip_prefix(owner.as_str())
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('#'))
                })
            },
            move |outcome: Result<usize, Error>| {
                let outcome = outcome.map_err(|error| format!("not all could be removed: {error}"));
                let count = outcome.as_ref().ok().copied();
                if let Some(Data::Map(mut fields)) = answer_data(&to, asked, outcome.map(drop)) {
                    if let Some(count) = count {
                        let count = i64::try_from(count).unwrap_or(i64::MAX);
                        fields.insert("removed".to_owned(), Data::Integer(count));
                    }
                    later.send_to_origin(origin, &to, Data::Map(fields));
                }
            },
        );
        if let Err(error) = sent {
            answer(host, from, reply, Err(error.to_string()));
        }
    }
}

/// Answers a message now, while it is being handled.
fn answer(host: &Handle, from: &str, reply: Option<Data>, outcome: Result<(), String>) {
    if let Some(answer) = answer_data(from, reply, outcome) {
        host.send(from, answer);
    }
}

/// `{ reply, ok, error? }` for a message that asked with an `id`.
fn answer_data(from: &str, reply: Option<Data>, outcome: Result<(), String>) -> Option<Data> {
    if let Err(error) = &outcome {
        tracing::debug!("shared: {from}: {error}");
    }
    let mut fields = BTreeMap::from([
        ("reply".to_owned(), reply?),
        ("ok".to_owned(), Data::Bool(outcome.is_ok())),
    ]);
    if let Err(error) = outcome {
        fields.insert("error".to_owned(), Data::String(error));
    }
    Some(Data::Map(fields))
}

/// One change a mod asked for, read from its message.
struct Edit {
    doc: String,
    kind: Kind,
}

enum Kind {
    // keep-sorted start
    Insert {
        path: Vec<Data>,
        at: Option<Data>,
        value: Data,
    },
    Move {
        path: Vec<Data>,
        from: Data,
        to: Data,
    },
    Remove {
        path: Vec<Data>,
    },
    Set {
        path: Vec<Data>,
        value: Data,
    },
    // keep-sorted end
}

impl Edit {
    fn read(message: &Data) -> Result<Self, String> {
        let Some(Data::String(doc)) = field(message, "doc") else {
            return Err("say which document: `doc = \"<name>\"`".to_owned());
        };
        let path = |key| match field(message, key) {
            Some(Data::List(path)) => Some(path.clone()),
            _ => None,
        };
        let value = || field(message, "value").cloned().unwrap_or(Data::Nil);
        let required = |key: &str| {
            field(message, key)
                .cloned()
                .ok_or_else(|| format!("a move needs `{key}`"))
        };
        let kind = if let Some(path) = path("set") {
            Kind::Set {
                path,
                value: value(),
            }
        } else if let Some(path) = path("insert") {
            Kind::Insert {
                path,
                at: field(message, "at").cloned(),
                value: value(),
            }
        } else if let Some(path) = path("move") {
            Kind::Move {
                path,
                from: required("from")?,
                to: required("to")?,
            }
        } else if let Some(path) = path("remove") {
            Kind::Remove { path }
        } else {
            return Err(
                "say what to do: `set`, `insert`, `move` or `remove`, each a path".to_owned(),
            );
        };
        Ok(Self {
            doc: doc.clone(),
            kind,
        })
    }

    /// About the most the change adds to the saved document: its value, and
    /// a new key its path may name.
    fn weight(&self) -> usize {
        let (path, value) = match &self.kind {
            Kind::Set { path, value } | Kind::Insert { path, value, .. } => (path, Some(value)),
            Kind::Move { path, .. } | Kind::Remove { path } => (path, None),
        };
        let path: usize = path.iter().map(path::weight).sum();
        path.saturating_add(value.map_or(0, path::weight))
    }

    /// Upper bound on the JSON bytes this edit can add to the projected view.
    fn json_growth(&self) -> usize {
        match &self.kind {
            Kind::Set { path, value } => {
                if matches!(value, Data::Nil) {
                    return 0;
                }
                let key = match path.last() {
                    Some(Data::String(key)) => path::json_str_len(key).saturating_add(2),
                    _ => 0,
                };
                key.saturating_add(path::data_json_size(value))
            },
            Kind::Insert { value, .. } => path::data_json_size(value).saturating_add(1),
            Kind::Move { .. } | Kind::Remove { .. } => 0,
        }
    }

    /// The live map container and key replaced by a non-nil `Set`, if any.
    fn replaced(&self, doc: &loro::LoroDoc) -> Option<(loro::ContainerID, String)> {
        match &self.kind {
            Kind::Set { path, value } if !matches!(value, Data::Nil) => {
                path::replaced_target(doc, path)
            },
            _ => None,
        }
    }

    /// Makes the change, only once all of it is known to be valid and to fit
    /// the document's limit: a refused edit changes nothing.
    fn apply(&self, document: &Document) -> Result<(), String> {
        let ops = match &self.kind {
            Kind::Set { path, value } => path::check(
                value,
                matches!(path.last(), Some(Data::Integer(_) | Data::Number(_))),
            )?,
            Kind::Insert { value, .. } => path::check(value, true)?,
            Kind::Move { .. } | Kind::Remove { .. } => 1,
        };
        document.room(ops).map_err(|error| error.to_string())?;
        let doc = document.loro();
        match &self.kind {
            Kind::Set { path, value } => path::set(doc, path, value),
            Kind::Insert { path, at, value } => path::insert(doc, path, at.as_ref(), value),
            Kind::Move { path, from, to } => path::mov(doc, path, from, to),
            Kind::Remove { path } => path::remove(doc, path),
        }
    }
}

fn field<'a>(message: &'a Data, key: &str) -> Option<&'a Data> {
    match message {
        Data::Map(fields) => fields.get(key),
        _ => None,
    }
}

/// The file a mod's document is kept in: the mod's name in hex, so any name
/// is safe on disk, then the document's.
/// The mod whose documents a sender writes: a component's are its mod's. A
/// mounted instance (`notes#2`) writes its own, as any mod may mount another
/// and drive it, except a chat's window as the shell shows it
/// (`window-3#shown`): core names it so only where `shell` mounts it, so it
/// writes its chat's, and reads them at `app.shared["window-3"]`.
fn writer(from: &str) -> &str {
    let mod_name = owner(from);
    match mod_name.split_once('#') {
        Some((name, _)) if chat_window(name) => name,
        _ => mod_name,
    }
}

fn doc_id(owner: &str, name: &str) -> Result<DocId, String> {
    let valid = (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'));
    if !valid {
        return Err(format!(
            "a document's name is 1 to 64 of a-z, 0-9, '-' and '_': {name:?}"
        ));
    }
    if owner.is_empty() || owner.len() > OWNER_BYTES {
        return Err(format!(
            "a mod's name is 1 to {OWNER_BYTES} bytes to keep documents"
        ));
    }
    let mut id = String::with_capacity(owner.len() * 2 + 1 + name.len());
    for byte in owner.bytes() {
        let _ = write!(id, "{byte:02x}");
    }
    id.push('.');
    id.push_str(name);
    DocId::new(id).map_err(|e| e.to_string())
}

/// The mod and the document a file's id names, as [`doc_id`] wrote them.
fn names(id: &DocId) -> Option<(String, String)> {
    let (owner, name) = id.as_str().split_once('.')?;
    let bytes = (0..owner.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(owner.get(at..at + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    Some((String::from_utf8(bytes).ok()?, name.to_owned()))
}

/// Publishes every document again when a burst changed some, from the sync
/// thread. Each is turned into data once, as it changes.
struct Publisher {
    host: Handle,
    docs: BTreeMap<String, BTreeMap<String, Data>>,
}

impl Events for Publisher {
    fn changed(&mut self, docs: &[(&DocId, &Document)], removed: &[DocId]) {
        for id in removed {
            if let Some((owner, name)) = names(id)
                && let Some(kept) = self.docs.get_mut(&owner)
            {
                kept.remove(&name);
                if kept.is_empty() {
                    self.docs.remove(&owner);
                }
            }
        }
        for (id, document) in docs {
            if let Some((owner, name)) = names(id) {
                self.docs
                    .entry(owner)
                    .or_default()
                    .insert(name, path::value(document.loro()));
            }
        }
        let published = self
            .docs
            .iter()
            .map(|(owner, docs)| (owner.clone(), Data::Map(docs.clone())))
            .collect();
        self.host.publish(Data::Map(published));
    }

    fn outgoing(&mut self, _doc: &DocId, _update: Vec<u8>) {
        // The sync worker has already sent the update to any native editors.
    }

    fn refused(&mut self, doc: &DocId, error: &Error) {
        tracing::warn!("shared: refused an update to {doc}: {error}");
    }

    fn failed(&mut self, doc: &DocId, error: &Error) {
        tracing::warn!("shared: {doc}: {error}");
    }
}
