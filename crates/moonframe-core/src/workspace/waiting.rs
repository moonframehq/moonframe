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
    /// How many tabs a drawn instance taught: more after a render when the
    /// shell was drawn without one of them.
    pub(super) learned: usize,
    /// Some may be missing from `tabs`, or stale.
    unread: bool,
    /// A [`TabsJob`] is under way.
    reading: bool,
}

/// What a waiting mod is called and the tab it offers, if any.
struct Known {
    /// What it was read from: once that changes, it is read again.
    source: Layers,
    /// The components and words it was read with, which its title may use.
    library: LibrarySnapshot,
    /// Those changed since: it is offered as it was until it is read again,
    /// so that no tab goes missing meanwhile.
    stale: bool,
    title: Option<String>,
    tab: Option<TabKind>,
}

impl Known {
    fn new(source: Layers, library: LibrarySnapshot, meta: Option<&Meta>) -> Self {
        Self {
            source,
            library,
            stale: false,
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

    /// The tab of `name` as lists of tabs show it.
    fn offer(&self, name: &str) -> Option<(Option<String>, TabKind)> {
        self.tab(name)
            .map(|(title, tab)| (title.clone(), tab.clone()))
    }

    /// Whether the tab of `name` is still to be read.
    fn wants(&self, name: &str) -> bool {
        self.tabs.get(name).is_none_or(|known| known.stale)
    }
}

/// Compares libraries by what they hold. Mods share the app's, so the last
/// answer is kept: a hundred of them compare every component once.
#[derive(Default)]
struct Compared(Option<(LibrarySnapshot, LibrarySnapshot, bool)>);

impl Compared {
    fn same(&mut self, now: &Library, before: &LibrarySnapshot) -> bool {
        if now.shares_snapshot(before) {
            return true;
        }
        if let Some((last_now, last_before, same)) = &self.0
            && now.shares_snapshot(last_now)
            && last_before.shares(before)
        {
            return *same;
        }
        let same = now.matches_snapshot(before);
        self.0 = Some((now.snapshot(), before.clone(), same));
        same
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
                    let read_with = Library::from_snapshot(library.clone());
                    // As it would load, but without its `init`: the first
                    // layer that works.
                    let loaded = source.iter().find_map(|(_, text)| {
                        let program = Program::Mod(text);
                        Module::replay(&name, program, &Data::Nil, &Data::Nil, &read_with).ok()
                    });
                    let known = Known::new(source, library, loaded.as_ref().map(Module::meta));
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
    /// Every mod was found again: forgets the tabs of those that changed,
    /// went, or loaded, and has those read again whose components or words
    /// changed.
    pub(super) fn recheck_tabs(&mut self) {
        let mut tabs = std::mem::take(&mut self.waiting.tabs);
        let mut compared = Compared::default();
        tabs.retain(|name, known| {
            let sources = &self.waiting.sources;
            let Some(now) = sources.get(name).filter(|now| **now == known.source) else {
                return false;
            };
            known.source = now.clone();
            let library = self.library_for(name);
            known.stale = !compared.same(library, &known.library);
            if !known.stale {
                known.library = library.snapshot();
            }
            true
        });
        self.waiting.unread =
            tabs.len() < self.waiting.sources.len() || tabs.values().any(|known| known.stale);
        self.waiting.tabs = tabs;
    }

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
            .filter(|(name, _)| self.waiting.wants(name))
            .map(|(name, source)| {
                let library = self.library_for(name).snapshot();
                (library, name.clone(), source.clone())
            })
            .collect();
        self.waiting.reading = !unknown.is_empty();
        self.waiting.reading.then_some(TabsJob(unknown))
    }

    /// Takes what a [`TabsJob`] read, and draws the views that list tabs if
    /// one is new or changed: true then. One whose files, components or words
    /// changed meanwhile is for the next job.
    pub fn show_tabs(&mut self, read: Option<WaitingTabs>) -> bool {
        self.waiting.reading = false;
        let mut changed = false;
        let mut compared = Compared::default();
        for (name, known) in read.map(|read| read.0).unwrap_or_default() {
            let same = (self.waiting.sources.get(&name)).is_some_and(|now| *now == known.source)
                && compared.same(self.library_for(&name), &known.library);
            if !same || !self.waiting.wants(&name) {
                continue;
            }
            let before = self.waiting.offer(&name);
            self.waiting.tabs.insert(name.clone(), known);
            changed |= self.waiting.offer(&name) != before;
        }
        if changed {
            self.redraw();
        }
        changed
    }

    /// Learns the tab of a mod that waits from the instance at `key`: the
    /// shell may need the tab's props to lay out that very instance.
    pub(super) fn learn_tab(&mut self, key: &str) {
        let Some(mounted) = self.instances.get(key) else {
            return;
        };
        if let InstanceOf::Mod(name) = &mounted.of
            && let Some(source) = self.waiting.sources.get(name)
            && self.waiting.wants(name)
            && let Some(meta) = mounted.slot.meta()
        {
            let library = self.library_for(name).snapshot();
            let known = Known::new(source.clone(), library, Some(meta));
            self.waiting.tabs.insert(name.clone(), known);
            self.waiting.learned += 1;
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
