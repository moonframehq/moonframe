//! What a window keeps, to send with it (`app:window-state`), and where one
//! someone sent starts from: a map from each part of the window (`#shown`,
//! `#shown/trip-map#trip`; empty for the mod itself) to its state, the same
//! on both sides whatever the mod is called.

use {super::*, crate::entries::RECEIVED};

impl Workspace {
    /// What `name`, its copy `id` and what they draw keep, by part. What is
    /// not drawn now, the copy or a panel closed in it, counts as it was last
    /// saved. `None` when nothing is kept.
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
        let copy = id.map(|id| format!("#{id}"));
        if let Some(persist) = self.persist.as_ref().filter(|_| !scratch(name)) {
            let own = |part: &str| {
                let rest = copy.as_deref().and_then(|copy| part.strip_prefix(copy));
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                    || part.is_empty()
                    || part.starts_with('/')
            };
            let all = state_key(name);
            for (key, saved) in persist.states(&all) {
                if let Some(part) = key.strip_prefix(&all).filter(|part| own(part)) {
                    states.entry(part.to_owned()).or_insert(saved);
                }
            }
        }
        if let Some(copy) = copy
            && !states.contains_key(&copy)
            && let Some(sent) = self.sent_state(&format!("{name}{copy}"))
        {
            states.insert(copy, sent);
        }
        states.retain(|_, state| *state != Data::Nil);
        (!states.is_empty()).then_some(Data::Map(states))
    }

    /// The state the received `module` was sent with.
    pub(super) fn sent_state(&self, module: &str) -> Option<Data> {
        let id = module.strip_prefix(RECEIVED)?.strip_prefix(':')?;
        let end = id.find(['#', '/']).unwrap_or(id.len());
        let (name, part) = module.split_at(RECEIVED.len() + 1 + end);
        let entry = self.roots.external_entries().get(name)?;
        entry.sent.get(part).cloned().map(data)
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
