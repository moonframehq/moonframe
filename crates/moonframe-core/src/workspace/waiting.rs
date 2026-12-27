//! The mods that load only once a view shows them (`on_mount` in an app's
//! `moonframe.toml`), and which tab each offers meanwhile. A chat app may
//! have a hundred: they are read on another thread, after the first frame,
//! and none of them starts.

use {
    super::{InstanceOf, Workspace, incremental::with_deep_stack},
    crate::{
        Data, TabKind,
        component::{Library, LibrarySnapshot},
        module::{Meta, Module, Program},
    },
    std::{
        collections::{BTreeMap, BTreeSet},
        path::PathBuf,
        sync::Arc,
        time::Instant,
    },
};

/// A mod's files, the highest layer first, as they were read.
pub(super) type Layers = Arc<Vec<(PathBuf, String)>>;

#[derive(Default)]
pub(super) struct Waiting {
    /// The mods that have not loaded.
    pub(super) sources: BTreeMap<String, Layers>,
    /// Those that did since the last look at what they drew.
    pub(super) activated: BTreeSet<String>,
    tabs: BTreeMap<String, Known>,
    /// Some may be missing from `tabs`.
    unread: bool,
    /// A [`TabsJob`] is under way.
    reading: bool,
}

/// What a waiting mod is called and the tab it offers, if any.
struct Known {
    /// What it was read from: once that changes, it is read again.
    source: Layers,
    title: Option<String>,
    tab: Option<TabKind>,
}

impl Known {
    fn new(source: Layers, meta: Option<&Meta>) -> Self {
        Self {
            source,
            title: meta.and_then(|meta| meta.title.clone()),
            tab: meta.and_then(|meta| meta.tab.clone()),
        }
    }
}

impl Waiting {
    /// The title and the tab of the mod `name`, as far as they are known.
    pub(super) fn tab(&self, name: &str) -> Option<(&Option<String>, &TabKind)> {
        let known = self.tabs.get(name)?;
        Some((&known.title, known.tab.as_ref()?))
    }

    /// How many are known: more after a render when it drew the first
    /// instance of one.
    pub(super) fn known(&self) -> usize {
        self.tabs.len()
    }

    /// Every mod was found again: forgets what is known of those that
    /// changed, went, or loaded.
    pub(super) fn reread(&mut self) {
        let sources = &self.sources;
        self.tabs.retain(|name, known| {
            let Some(now) = sources.get(name).filter(|now| **now == known.source) else {
                return false;
            };
            known.source = now.clone();
            true
        });
        self.unread = self.tabs.len() < self.sources.len();
    }
}

/// Reads the tabs of the mods that wait, on a thread of its own: no Luau
/// state crosses threads.
pub struct TabsJob(Vec<(LibrarySnapshot, String, Layers)>);

/// What a [`TabsJob`] read, for [`Workspace::show_tabs`].
pub struct WaitingTabs(Vec<(String, Known)>);

impl TabsJob {
    /// `None` only when no thread could start.
    pub fn run(self) -> Option<WaitingTabs> {
        with_deep_stack(|| {
            let started = Instant::now();
            let read: Vec<_> = (self.0.into_iter())
                .map(|(library, name, source)| {
                    let library = Library::from_snapshot(library);
                    // As it would load, but without its `init`: the first
                    // layer that works.
                    let loaded = source.iter().find_map(|(_, text)| {
                        let program = Program::Mod(text);
                        Module::replay(&name, program, &Data::Nil, &Data::Nil, &library).ok()
                    });
                    let known = Known::new(source, loaded.as_ref().map(Module::meta));
                    (name, known)
                })
                .collect();
            tracing::debug!(target: "moonframe::perf", elapsed = ?started.elapsed(),
                mods = read.len(), "tabs of waiting mods read");
            WaitingTabs(read)
        })
    }
}

impl Workspace {
    /// Whether [`Self::tabs_job`] has something to read. Cheap enough to ask
    /// at each frame.
    pub fn tabs_unread(&self) -> bool {
        self.waiting.unread && !self.waiting.reading
    }

    /// What to run on another thread to learn the tabs of the mods that wait,
    /// for [`Self::show_tabs`]; `None` when they are known, or being read.
    pub fn tabs_job(&mut self) -> Option<TabsJob> {
        if !self.tabs_unread() {
            return None;
        }
        self.waiting.unread = false;
        let unknown: Vec<_> = (self.waiting.sources.iter())
            .filter(|(name, _)| !self.waiting.tabs.contains_key(*name))
            .map(|(name, source)| {
                let library = self.library_for(name).snapshot();
                (library, name.clone(), source.clone())
            })
            .collect();
        self.waiting.reading = !unknown.is_empty();
        self.waiting.reading.then_some(TabsJob(unknown))
    }

    /// Takes what a [`TabsJob`] read, and draws the views that list tabs if
    /// there is a new one: true then. One whose files changed meanwhile is
    /// for the next job.
    pub fn show_tabs(&mut self, read: Option<WaitingTabs>) -> bool {
        self.waiting.reading = false;
        let mut found = false;
        for (name, known) in read.map(|read| read.0).unwrap_or_default() {
            let same = (self.waiting.sources.get(&name)).is_some_and(|now| *now == known.source);
            if same && !self.waiting.tabs.contains_key(&name) {
                found |= known.tab.is_some();
                self.waiting.tabs.insert(name, known);
            }
        }
        if found {
            self.redraw();
        }
        found
    }

    /// Learns the tab of a mod that waits from the instance at `key`: the
    /// shell may need the tab's props to lay out that very instance.
    pub(super) fn learn_tab(&mut self, key: &str) {
        let Some(mounted) = self.instances.get(key) else {
            return;
        };
        if let InstanceOf::Mod(name) = &mounted.of
            && let Some(source) = self.waiting.sources.get(name)
            && let Some(meta) = mounted.slot.meta()
        {
            let known = Known::new(source.clone(), Some(meta));
            self.waiting.tabs.insert(name.clone(), known);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_the_apps_own_mods_offer_a_tab() {
        let read = |name: &str| {
            let text = "return mod { tab = { title = 'Chats' }, view = function() end }";
            let source = Layers::new(vec![(PathBuf::from("main.luau"), text.to_owned())]);
            let job = TabsJob(vec![(
                Library::default().snapshot(),
                name.to_owned(),
                source,
            )]);
            job.run().unwrap().0.remove(0).1.tab
        };
        assert!(read("window-1").is_some());
        // Someone else's is confined here too.
        assert!(read(&format!("{}:window", crate::entries::RECEIVED)).is_none());
    }
}
