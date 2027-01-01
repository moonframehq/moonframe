//! Starting another window's mods from this one's.

use {
    super::*,
    crate::persist::{Persist, PrefixReader, state_key},
    std::sync::{Arc, Mutex, MutexGuard, PoisonError},
};

type States = BTreeMap<String, Data>;

/// What each mod of a workspace has at one moment, for the mods of another
/// window to start from ([`Workspace::handover`]). What those save from there
/// stays in memory, so that one closed and opened again goes on from its own
/// state, and ends with their window.
pub struct Handover {
    states: Arc<Mutex<States>>,
    topics: BTreeMap<String, Data>,
}

impl Handover {
    /// Has the mods not drawn as it was made go on from `saved`, as they
    /// would in the window it was made from.
    #[must_use]
    pub fn or_saved(self, saved: BTreeMap<String, Data>) -> Self {
        {
            let mut states = locked(&self.states);
            for (key, state) in saved {
                states.entry(key).or_insert(state);
            }
        }
        self
    }
}

fn locked(states: &Mutex<States>) -> MutexGuard<'_, States> {
    states.lock().unwrap_or_else(PoisonError::into_inner)
}

fn with_prefix(states: &Mutex<States>, prefix: &str) -> States {
    (locked(states).iter())
        .filter(|(key, _)| key.starts_with(prefix))
        .map(|(key, state)| (key.clone(), state.clone()))
        .collect()
}

impl Persist for Handover {
    fn state(&self, key: &str) -> Option<Data> {
        locked(&self.states).get(key).cloned()
    }

    fn states_with_prefix(&self, prefix: &str) -> BTreeMap<String, Data> {
        with_prefix(&self.states, prefix)
    }

    fn prefix_reader(&self) -> Option<PrefixReader> {
        let states = self.states.clone();
        Some(Box::new(move |prefix| with_prefix(&states, prefix)))
    }

    fn save_state(&self, key: &str, value: &Data) {
        locked(&self.states).insert(key.to_owned(), value.clone());
    }

    fn forget_states(&self, prefix: &str) {
        locked(&self.states).retain(|key, _| !key.starts_with(prefix));
    }

    fn topics(&self) -> BTreeMap<String, Data> {
        self.topics.clone()
    }

    /// The workspace has each topic's last value, and reads none back.
    fn save_topic(&self, _: &str, _: &Data) {}
}

impl Workspace {
    /// The state each mod has now, but a scratch or previewed one's, and the
    /// topics they published. Those not drawn now are left out: for them, hand
    /// [`Handover::or_saved`] what [`Self::window_state_reader`], taken at the
    /// same moment, reads off the UI thread for [`Self::window_state_prefix`]
    /// of no name.
    pub fn handover(&self) -> Handover {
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
            states: Arc::new(Mutex::new(states)),
            topics: self.topics.clone(),
        }
    }
}
