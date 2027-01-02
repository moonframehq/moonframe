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
    /// the window's thread never waits on SQLite or disk. It sees every save
    /// made before it was.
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

/// Where the state of a `part` of `module` is kept, with the part as a sent
/// window names it: empty for the module itself, else `#shown` or
/// `#shown/record-views#deals`. `None` when it names no part.
pub fn part_state_key(module: &str, part: &str) -> Option<String> {
    let instance =
        part.starts_with(['#', '/']) && part.split_once('#').is_some_and(|(_, id)| !id.is_empty());
    (part.is_empty() || instance).then(|| format!("{}{part}", state_key(module)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_kept_where_its_instance_is() {
        for (part, key) in [
            ("", "mod:received:app"),
            ("#shown", "mod:received:app#shown"),
            (
                "#shown/record-views#deals",
                "mod:received:app#shown/record-views#deals",
            ),
            ("/tally#t", "mod:received:app/tally#t"),
        ] {
            assert_eq!(part_state_key("received:app", part).as_deref(), Some(key));
        }
        for part in ["#", "/tally", "/tally#", "shown", "mod:x#shown", "2#shown"] {
            assert_eq!(part_state_key("received:app", part), None, "{part}");
        }
    }
}
