//! What a window keeps, to send with it (`app:window-state`), and where one
//! someone sent starts from: a map from each part of the window (`#shown`,
//! `#shown/trip-map#trip`; empty for the mod itself) to its state, the same
//! on both sides whatever the mod is called.

use {super::*, crate::entries::RECEIVED, std::io::Read as _};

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
