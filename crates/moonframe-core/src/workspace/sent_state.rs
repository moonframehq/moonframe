//! What a window keeps, to send with it (`app:window-state`), and where one
//! someone sent starts from: a map from each part of the window (`#shown`,
//! `#shown/trip-map#trip`; empty for the mod itself) to its state, the same
//! on both sides whatever the mod is called.

use {
    super::*,
    crate::entries::RECEIVED,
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
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut text = String::new();
        std::fs::File::open(window_dir.parent()?.join(FILE))
            .ok()?
            .take(MOST)
            .read_to_string(&mut text)
            .ok()?;
        let raw: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&text).ok()?;
        let parts: BTreeMap<String, serde_json::Value> = raw.into_iter().collect();
        Some(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            parts: Arc::new(parts),
        })
    }

    pub(crate) fn get(&self, part: &str) -> Option<Data> {
        self.parts.get(part).map(data)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, Data)> {
        self.parts.iter().map(|(part, value)| (part, data(value)))
    }
}

impl Workspace {
    /// What `name` and what it draws keep, by part. Saved states for the mod
    /// and any component it drew (including ones currently closed or unmounted)
    /// are included, with live instances taking precedence. `None` when
    /// nothing is kept.
    pub fn window_state(&self, name: &str, id: Option<&str>) -> Option<Data> {
        let part = |key: &str| {
            let rest = key.strip_prefix(name)?;
            (rest.is_empty() || rest.starts_with(['#', '/'])).then(|| rest.to_owned())
        };
        let mut states = BTreeMap::new();
        if let Some(persist) = &self.persist {
            let prefix = state_key(name);
            for (key, saved) in persist.states_with_prefix(&prefix) {
                if let Some(module) = key.strip_prefix("mod:")
                    && let Some(part) = part(module)
                {
                    states.insert(part, saved);
                }
            }
        }
        if let Some(sent) = self.roots.sent_states().get(name) {
            for (part, value) in sent.iter() {
                states.entry(part.clone()).or_insert(value);
            }
        }
        let mods = self.mods.iter();
        let drawn = self
            .instances
            .iter()
            .map(|(key, mounted)| (key, &mounted.slot));
        for (key, slot) in mods.chain(drawn) {
            if let Some(part) = part(key)
                && let Some(Ok(state)) = slot.state()
            {
                states.insert(part, state);
            }
        }
        if let Some(id) = id {
            let copy = format!("#{id}");
            if !states.contains_key(&copy)
                && let Some(saved) = self.restore(&format!("{name}{copy}"))
            {
                states.insert(copy, saved);
            }
        }
        states.retain(|_, state| *state != Data::Nil);
        (!states.is_empty()).then_some(Data::Map(states))
    }

    /// The state the received `module` was sent with, from its preloaded entry.
    pub(super) fn sent_state(&self, module: &str) -> Option<Data> {
        let id = module.strip_prefix(RECEIVED)?.strip_prefix(':')?;
        let end = id.find(['#', '/']).unwrap_or(id.len());
        let (name, part) = module.split_at(RECEIVED.len() + 1 + end);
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
