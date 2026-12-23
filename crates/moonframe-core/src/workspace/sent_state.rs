//! What a window keeps, to send with it (`app:window-state`), and where one
//! someone sent starts from: a map from each part of the window (`#shown`,
//! `#shown/trip-map#trip`; empty for the mod itself) to its state, the same
//! on both sides whatever the mod is called.

use {
    super::*,
    crate::{entries::RECEIVED, sketch::sketch},
    std::io::Read as _,
};

/// The file beside a received mod's folder that holds it.
const FILE: &str = "state.json";
/// The largest one read.
const MOST: u64 = 1 << 20;

impl Workspace {
    /// What `name` and what it draws keep, by part. The copy `id` counts as
    /// it was last saved when it is not drawn. `None` when nothing is kept.
    pub fn window_state(&self, name: &str, id: Option<&str>) -> Option<Data> {
        let part = |key: &str| {
            let rest = key.strip_prefix(name)?;
            (rest.is_empty() || rest.starts_with(['#', '/'])).then(|| rest.to_owned())
        };
        let mods = self.mods.iter();
        let drawn = self
            .instances
            .iter()
            .map(|(key, mounted)| (key, &mounted.slot));
        let mut states: BTreeMap<String, Data> = mods
            .chain(drawn)
            .filter_map(|(key, slot)| Some((part(key)?, slot.state()?.ok()?)))
            .collect();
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

    /// The copy `id` of `name`, or the mod itself when that is not drawn, as
    /// a small picture: its icons and colors, with text as bars.
    pub fn window_sketch(&self, name: &str, id: Option<&str>) -> Option<Data> {
        let copy = id.and_then(|id| sketch(self, &format!("{name}#{id}")));
        copy.or_else(|| sketch(self, name)).map(data)
    }

    /// Starts the copy `id` of `name` again from `states`, what
    /// [`Self::window_state`] said of it, with the files as they are now. A
    /// part that `states` lacks starts as new, and one not drawn starts from
    /// there as it is.
    pub fn restore_window(&mut self, name: &str, id: &str, states: BTreeMap<String, Data>) {
        let copy = format!("{name}#{id}");
        let inside = |key: &str| {
            key.strip_prefix(&copy)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        // Those drawn now keep their state as they are dropped, unless what
        // they start from is known.
        let drawn: Vec<String> = self
            .instances
            .keys()
            .filter(|key| inside(key))
            .cloned()
            .collect();
        for key in drawn {
            self.instances.remove(&key);
            self.returned.insert(key, Data::Nil);
        }
        self.returned.insert(copy.clone(), Data::Nil);
        for (part, state) in states {
            let key = format!("{name}{part}");
            if inside(&key) {
                self.returned.insert(key, state);
            }
        }
        if let Some(persist) = &self.persist {
            for (key, state) in self.returned.iter().filter(|(key, _)| inside(key)) {
                persist.save_state(&state_key(key), state);
            }
        }
        // Its own files may have changed with it, before the app hears so.
        self.settle();
    }

    /// The state the received `module` was sent with.
    pub(super) fn sent_state(&self, module: &str) -> Option<Data> {
        let id = module.strip_prefix(RECEIVED)?.strip_prefix(':')?;
        let end = id.find(['#', '/']).unwrap_or(id.len());
        let (name, part) = module.split_at(RECEIVED.len() + 1 + end);
        let folder = &self.roots.external_entries().get(name)?.path;
        let mut text = String::new();
        std::fs::File::open(folder.parent()?.join(FILE))
            .ok()?
            .take(MOST)
            .read_to_string(&mut text)
            .ok()?;
        let mut states: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&text).ok()?;
        states.remove(part).map(data)
    }
}

/// JSON as a mod has it.
fn data(value: serde_json::Value) -> Data {
    use serde_json::Value;
    match value {
        Value::Null => Data::Nil,
        Value::Bool(on) => Data::Bool(on),
        Value::Number(number) => number.as_i64().map_or_else(
            || Data::Number(number.as_f64().unwrap_or_default()),
            Data::Integer,
        ),
        Value::String(text) => Data::String(text),
        Value::Array(items) => Data::List(items.into_iter().map(data).collect()),
        Value::Object(fields) => Data::Map(
            fields
                .into_iter()
                .map(|(key, value)| (key, data(value)))
                .collect(),
        ),
    }
}
