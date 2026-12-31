//! What outlives the app: each mod's state and the topics mods publish. The
//! workspace saves through [`Persist`], so the core stays free of any
//! database; `moonframe-store` keeps it in SQLite.

use {crate::Data, std::collections::BTreeMap};

/// Reads every saved state whose key starts with `prefix`, off the main thread.
pub type PrefixReader = Box<dyn Fn(&str) -> BTreeMap<String, Data> + Send + Sync>;

/// Somewhere to keep state between runs. Saves may be queued: a read right
/// after a save is allowed to see the older value.
pub trait Persist {
    /// The state saved at `key`, such as `mod:explorer`.
    fn state(&self, key: &str) -> Option<Data>;
    /// Every saved state whose key starts with `prefix`, such as `mod:window-1`.
    fn states_with_prefix(&self, _prefix: &str) -> BTreeMap<String, Data> {
        BTreeMap::new()
    }
    /// A handle that reads saved states by prefix on a background thread, so
    /// the window's thread never waits on SQLite or disk.
    fn prefix_reader(&self) -> Option<PrefixReader> {
        None
    }
    fn save_state(&self, key: &str, value: &Data);
    /// Drops every saved state whose key starts with `prefix`, after the saves
    /// before it.
    fn forget_states(&self, _prefix: &str) {}
    /// Every topic's last value.
    fn topics(&self) -> BTreeMap<String, Data>;
    fn save_topic(&self, name: &str, value: &Data);
    /// Waits until every save so far is kept: for quitting.
    fn flush(&self) {}
    /// Whether it keeps what it is given: with `false`, mods start from its
    /// states and nothing is saved.
    fn keeps(&self) -> bool {
        true
    }
}

/// The topics saved, without those cleared since.
pub(crate) fn saved_topics(persist: &dyn Persist) -> BTreeMap<String, Data> {
    let mut topics = persist.topics();
    topics.retain(|_, value| *value != Data::Nil);
    topics
}

/// Where a module's state is kept.
pub(crate) fn state_key(module: &str) -> String {
    format!("mod:{module}")
}
