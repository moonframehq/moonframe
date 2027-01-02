//! What a window keeps, to send with it (`app:window-state`), and where one
//! someone sent starts from: a map from each part of the window (`#shown`,
//! `#shown/trip-map#trip`; empty for the mod itself) to its state, the same
//! on both sides whatever the mod is called.

use {
    super::*,
    crate::{
        WindowStateRequest,
        entries::{RECEIVED, TRYOUT},
        sketch::sketch,
    },
    std::{
        io::Read as _,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
    },
};

/// The file beside a received mod's folder that holds it.
const FILE: &str = "state.json";
/// The largest one read.
const MOST: u64 = 1 << 20;

/// Preloaded initial state of a received mod, read and parsed once off the main
/// thread when its entry is registered so drawing never waits on file I/O.
/// Stored as JSON values rather than [`Data`] so [`Roots`] stays `RefUnwindSafe`.
#[derive(Clone, Debug)]
pub(crate) struct SentState {
    id: u64,
    parts: Arc<BTreeMap<String, serde_json::Value>>,
}

impl PartialEq for SentState {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for SentState {}

impl SentState {
    /// Reads and parses the `state.json` beside `window_dir`, up to [`MOST`].
    pub(crate) fn load(window_dir: &Path) -> Option<Self> {
        let mut text = String::new();
        std::fs::File::open(window_dir.parent()?.join(FILE))
            .ok()?
            .take(MOST)
            .read_to_string(&mut text)
            .ok()?;
        let raw: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&text).ok()?;
        Some(Self::new(raw))
    }

    pub(crate) fn new(raw: serde_json::Map<String, serde_json::Value>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let parts = raw.into_iter().collect();
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            parts: Arc::new(parts),
        }
    }

    pub(crate) fn get(&self, part: &str) -> Option<Data> {
        self.parts.get(part).map(data)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, Data)> {
        self.parts.iter().map(|(part, value)| (part, data(value)))
    }
}

/// What the copies put back by `app:window-restore` start from next.
#[derive(Default)]
pub(super) struct Returned {
    /// The state each part starts from, by key; `Nil` starts it as new.
    states: BTreeMap<String, Data>,
    /// The parts of each copy that started since it was put back. What is
    /// saved for any other is from before, as saves are queued.
    started: BTreeMap<String, BTreeSet<String>>,
    /// They start as if their files changed while they were drawn.
    pub(super) reloads: bool,
}

impl Returned {
    /// What `key` starts from, once. `None` leaves it to what is saved.
    pub(super) fn start(&mut self, key: &str) -> Option<Data> {
        let state = self.states.remove(key);
        let started = self.started.get_mut(copy_of(key));
        let first = started.is_some_and(|started| started.insert(key.to_owned()));
        state.or(first.then_some(Data::Nil))
    }

    /// Whether what is saved for `key` is from before its copy was put back.
    fn outdates(&self, key: &str) -> bool {
        self.started
            .get(copy_of(key))
            .is_some_and(|started| !started.contains(key))
    }

    /// Starts `copy` again from `states`, forgetting what an earlier one left.
    fn put_back(&mut self, copy: String, states: BTreeMap<String, Data>) {
        self.states.retain(|key, _| copy_of(key) != copy);
        self.states.extend(states);
        self.started.insert(copy, BTreeSet::new());
    }
}

/// The mounted copy `key` is part of: `window-1#shown` of
/// `window-1#shown/trip-map#trip`.
fn copy_of(key: &str) -> &str {
    key.split_once('/').map_or(key, |(copy, _)| copy)
}

/// Which part of the mod `name` the instance `key` is, if of it.
fn part_of(name: &str, key: &str) -> Option<String> {
    let rest = key.strip_prefix(name)?;
    (rest.is_empty() || rest.starts_with(['#', '/'])).then(|| rest.to_owned())
}

impl Workspace {
    /// Prefix of saved state keys belonging to `name`, for reading them off
    /// the main thread via [`Self::window_state_reader`].
    pub fn window_state_prefix(name: &str) -> String {
        state_key(name)
    }

    /// Background reader for saved states, so a window answering
    /// `app:window-state` never touches SQLite or disk on the UI thread.
    pub fn window_state_reader(&self) -> Option<crate::PrefixReader> {
        self.persist.as_ref()?.prefix_reader()
    }

    /// The answer to `request`, with `saved` what [`Self::window_state_reader`]
    /// read for it. Reads no file or database.
    pub fn answer_window_state(
        &self,
        request: &WindowStateRequest,
        saved: BTreeMap<String, Data>,
    ) -> Data {
        let state = self.kept_states(&request.of, saved, request.drawn.clone());
        let sketch = request
            .sketch
            .then(|| self.window_sketch(&request.of, request.id.as_deref()))
            .flatten();
        let mut answer = request.answer(state, sketch);
        if let Some(instance) = &request.instance
            && let Data::Map(fields) = &mut answer
        {
            let present = part_of(&request.of, instance).is_some() && self.slot(instance).is_some();
            fields.insert("present".to_owned(), Data::Bool(present));
        }
        answer
    }

    /// What the drawn parts of `name` keep now, by part, and those put back
    /// but not drawn since. `Nil` is one that starts as new.
    pub(super) fn drawn_states(&self, name: &str) -> BTreeMap<String, Data> {
        let mut states: BTreeMap<String, Data> = self
            .returned
            .states
            .iter()
            .filter_map(|(key, state)| Some((part_of(name, key)?, state.clone())))
            .collect();
        let mods = self.mods.iter();
        let instances = self
            .instances
            .iter()
            .map(|(key, mounted)| (key, &mounted.slot));
        for (key, slot) in mods.chain(instances) {
            if let Some(part) = part_of(name, key)
                && let Some(Ok(state)) = slot.state()
            {
                states.insert(part, state);
            }
        }
        states
    }

    /// [`Self::drawn_states`], with `Nil` too for a drawn part whose state
    /// cannot be kept. A part that did not load is not there.
    pub(crate) fn states_or_nil(&self, name: &str) -> BTreeMap<String, Data> {
        let mut states = self.drawn_states(name);
        let mods = self.mods.iter();
        let instances = self
            .instances
            .iter()
            .map(|(key, mounted)| (key, &mounted.slot));
        for (key, slot) in mods.chain(instances) {
            if let Some(part) = part_of(name, key)
                && let Some(Err(_)) = slot.state()
            {
                states.insert(part, Data::Nil);
            }
        }
        states
    }

    /// The states of `name` by part: those `drawn`, else those `saved`, else
    /// what it was sent with. `None` when nothing is kept.
    fn kept_states(
        &self,
        name: &str,
        saved: BTreeMap<String, Data>,
        drawn: BTreeMap<String, Data>,
    ) -> Option<Data> {
        let mut states = BTreeMap::new();
        for (key, value) in saved {
            if let Some(module) = key.strip_prefix("mod:")
                && let Some(part) = part_of(name, module)
                && !self.returned.outdates(module)
            {
                states.insert(part, value);
            }
        }
        if let Some(sent) = self.roots.sent_states().get(name) {
            for (part, value) in sent.iter() {
                states.entry(part.clone()).or_insert(value);
            }
        }
        states.extend(drawn);
        states.retain(|_, state| *state != Data::Nil);
        (!states.is_empty()).then_some(Data::Map(states))
    }

    /// What `name` and what it draws keep, by part. Saved states for the mod
    /// and any component it drew (including ones currently closed or unmounted)
    /// are included, with live instances taking precedence. `None` when
    /// nothing is kept. Live UI hosts should use [`Self::window_state_reader`]
    /// on a background thread and [`Self::answer_window_state`].
    pub fn window_state(&self, name: &str, id: Option<&str>) -> Option<Data> {
        let mut saved = self
            .persist
            .as_ref()
            .map(|persist| persist.states_with_prefix(&state_key(name)))
            .unwrap_or_default();
        if let Some(id) = id {
            let key = state_key(&format!("{name}#{id}"));
            if !saved.contains_key(&key)
                && let Some(value) = self
                    .persist
                    .as_ref()
                    .and_then(|persist| persist.state(&key))
            {
                saved.insert(key, value);
            }
        }
        self.kept_states(name, saved, self.drawn_states(name))
    }

    /// The copy `id` of `name`, or the mod itself when that is not drawn, as
    /// a small picture: its icons and colors, with text as bars.
    pub fn window_sketch(&self, name: &str, id: Option<&str>) -> Option<Data> {
        let copy = id.and_then(|id| sketch(self, &format!("{name}#{id}")));
        copy.or_else(|| sketch(self, name)).as_ref().map(data)
    }

    /// Starts the copy `id` of `name` again from `states`, what
    /// [`Self::window_state`] said of it, with the files as they are now. A
    /// part that `states` lacks starts as new, and one not drawn starts from
    /// there as it is.
    pub fn restore_window(&mut self, name: &str, id: &str, states: BTreeMap<String, Data>) {
        let copy = format!("{name}#{id}");
        // Those drawn now would keep their state as they are dropped.
        let drawn: Vec<String> = self
            .instances
            .keys()
            .filter(|key| copy_of(key) == copy)
            .cloned()
            .collect();
        let mut starts = BTreeMap::from([(copy.clone(), Data::Nil)]);
        for key in drawn {
            self.instances.remove(&key);
            starts.insert(key, Data::Nil);
        }
        for (part, state) in states {
            let key = format!("{name}{part}");
            if copy_of(&key) == copy {
                starts.insert(key, state);
            }
        }
        if let Some(persist) = &self.persist {
            // A part neither drawn nor in `states` kept what it had later.
            persist.forget_states(&format!("{}/", state_key(&copy)));
            for (key, state) in &starts {
                persist.save_state(&state_key(key), state);
            }
        }
        self.returned.put_back(copy, starts);
        // Its own files may have changed with it, before the app hears so.
        self.settle();
    }

    /// [`Self::restore_window`] of a workspace that draws nothing else, where
    /// `init` is told what a live reload tells it.
    pub(crate) fn reload_window(&mut self, name: &str, id: &str, states: BTreeMap<String, Data>) {
        self.returned.reloads = true;
        self.restore_window(name, id, states);
    }

    /// The state the received `module` was sent with, from its preloaded entry.
    pub(super) fn sent_state(&self, module: &str) -> Option<Data> {
        let (namespace, _) = module.split_once(':')?;
        if !matches!(namespace, RECEIVED | TRYOUT) {
            return None;
        }
        let (name, part) = module.split_at(module.find(['#', '/']).unwrap_or(module.len()));
        self.roots.sent_states().get(name)?.get(part)
    }
}

/// JSON as a mod has it.
fn data(value: &serde_json::Value) -> Data {
    use serde_json::Value;
    match value {
        Value::Null => Data::Nil,
        Value::Bool(on) => Data::Bool(*on),
        Value::Number(number) => number.as_i64().map_or_else(
            || Data::Number(number.as_f64().unwrap_or_default()),
            Data::Integer,
        ),
        Value::String(text) => Data::String(text.clone()),
        Value::Array(items) => Data::List(items.iter().map(data).collect()),
        Value::Object(fields) => Data::Map(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), data(value)))
                .collect(),
        ),
    }
}
