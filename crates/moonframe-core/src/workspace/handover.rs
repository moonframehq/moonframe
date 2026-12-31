//! Starting another window's mods from this one's.

use {
    super::*,
    crate::persist::{Persist, state_key},
};

/// What each mod of a workspace has at one moment, for the mods of another
/// window to start from ([`Workspace::handover`]). It keeps nothing given to
/// it: the two go their own ways from there.
struct Handover {
    states: BTreeMap<String, Data>,
    topics: BTreeMap<String, Data>,
}

impl Persist for Handover {
    fn state(&self, key: &str) -> Option<Data> {
        self.states.get(key).cloned()
    }

    fn save_state(&self, _: &str, _: &Data) {}

    fn topics(&self) -> BTreeMap<String, Data> {
        self.topics.clone()
    }

    fn save_topic(&self, _: &str, _: &Data) {}

    fn keeps(&self) -> bool {
        false
    }
}

impl Workspace {
    /// The state each mod has now, but a scratch or previewed one's, and the
    /// topics they published. One whose state cannot be read is left out,
    /// and starts from its `init`.
    pub fn handover(&self) -> impl Persist + use<> {
        let mods = (self.mods.iter()).map(|(name, slot)| (name.as_str(), name.as_str(), slot));
        let instances = (self.instances.iter())
            .map(|(key, mounted)| (key.as_str(), mounted.owner.as_str(), &mounted.slot));
        let states = std::iter::once((SHELL, SHELL, &self.shell))
            .chain(mods)
            .chain(instances)
            .filter(|(key, owner, _)| !scratch(key) && !scratch(owner) && !owner.starts_with(DEMO))
            .filter_map(|(key, _, slot)| {
                Some((state_key(key), slot.module.as_ref()?.state().ok()?))
            })
            .collect();
        Handover {
            states,
            topics: self.topics.clone(),
        }
    }
}
