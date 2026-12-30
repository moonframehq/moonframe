//! What tells the shell that a mod it draws broke, for an app that mends its
//! windows by itself. A shell that hears the topic `app/broken` gets the list
//! of what is broken now, each time that changes: `{ mod, copy, key, error,
//! phase, props?, msg?, loads }`, empty once all draws again. `copy` is the
//! mounted copy (`shown` of `window-5#shown`), `key` the part of it that
//! broke, `phase` `"load"`, `"update"` or `"view"`, `props` what the copy is
//! drawn with, and `msg` the message its `update` failed on.
//!
//! No other mod hears it: an error may quote what a window holds.

use super::*;

const TOPIC_NAME: &str = "app/broken";
/// The longest error told, in characters.
const MAX_ERROR: usize = 2000;

#[derive(Default)]
pub(super) struct Breaks {
    /// The last message each module's `update` failed on, by key.
    failed: BTreeMap<String, Data>,
    /// What the shell was last told, by key, and which load of it heard.
    told: Vec<(String, u64, String)>,
    heard: u64,
}

impl Breaks {
    /// `update` of the module `key` failed on `msg`.
    pub(super) fn failed(&mut self, key: &str, msg: Data) {
        self.failed.insert(key.to_owned(), msg);
    }
}

impl Slot {
    fn breaks(&self) -> bool {
        self.error().is_some() || !self.broken.is_empty()
    }
}

impl Workspace {
    /// The news for the shell when what is broken changed. While nothing is,
    /// which is nearly always, this only looks at each drawn part.
    pub(super) fn told_broken(&mut self) -> Option<(String, String, Data)> {
        let now: Vec<(&String, &Slot)> = self
            .instances
            .iter()
            .filter(|(key, mounted)| mounted.slot.breaks() && copy_of(key).is_some())
            .map(|(key, mounted)| (key, &mounted.slot))
            .collect();
        if now.is_empty() && self.breaks.told.is_empty() {
            return None;
        }
        let shell = self.shell.module.as_ref()?;
        if !shell.accepts_topic(TOPIC_NAME, &Data::Nil) {
            return None;
        }
        let told: Vec<(String, u64, String)> = now
            .iter()
            .map(|(key, slot)| ((*key).clone(), slot.loads, error_of(slot)))
            .collect();
        if told == self.breaks.told && self.breaks.heard == self.shell.loads {
            return None;
        }
        let list = now
            .iter()
            .zip(&told)
            .filter_map(|((key, slot), (.., error))| self.broken_part(key, slot, error))
            .collect();
        self.breaks
            .failed
            .retain(|key, _| told.iter().any(|(broken, ..)| broken == key));
        self.breaks.told = told;
        self.breaks.heard = self.shell.loads;
        Some((
            format!("{TOPIC}{TOPIC_NAME}"),
            SHELL.to_owned(),
            messages::topic_message(TOPIC_NAME, &Data::List(list)),
        ))
    }

    fn broken_part(&self, key: &str, slot: &Slot, error: &str) -> Option<Data> {
        let (name, copy) = copy_of(key)?;
        let phase = if slot.load_error.is_some() {
            "load"
        } else if slot.update_error.is_some() {
            "update"
        } else {
            "view"
        };
        let mut part = BTreeMap::from([
            ("mod".to_owned(), Data::from(name)),
            ("copy".to_owned(), Data::from(copy)),
            ("key".to_owned(), Data::from(key)),
            ("error".to_owned(), Data::from(error)),
            ("phase".to_owned(), Data::from(phase)),
            (
                "loads".to_owned(),
                Data::Integer(i64::try_from(slot.loads).unwrap_or(i64::MAX)),
            ),
        ]);
        let drawn = self.instances.get(&format!("{name}#{copy}"));
        if let Some(props) = drawn.map(|copy| &copy.slot.props)
            && *props != Data::Nil
        {
            part.insert("props".to_owned(), props.clone());
        }
        if let Some(msg) = self.breaks.failed.get(key).filter(|_| phase == "update") {
            part.insert("msg".to_owned(), msg.clone());
        }
        Some(Data::Map(part))
    }

    /// What is wrong with each part of the copy `copy` (`window-5#shown`)
    /// drawn now, as [`Self::told_broken`] says it.
    pub(crate) fn broken_in(&self, copy: &str) -> Vec<String> {
        self.instances
            .iter()
            .filter(|(key, mounted)| {
                let rest = key.strip_prefix(copy);
                mounted.slot.breaks()
                    && rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
            .map(|(_, mounted)| error_of(&mounted.slot))
            .collect()
    }
}

/// The mod and the copy of it that `key` is part of, unless the shell's own.
fn copy_of(key: &str) -> Option<(&str, &str)> {
    let copy = key.split_once('/').map_or(key, |(copy, _)| copy);
    copy.split_once('#')
}

fn error_of(slot: &Slot) -> String {
    let error = slot.error().or(slot.broken.first());
    let text = error.map(ToString::to_string).unwrap_or_default();
    text.chars().take(MAX_ERROR).collect()
}
