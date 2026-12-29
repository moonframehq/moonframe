//! What the Components window shows, which nothing loads before it opens:
//! every component described and drawn on another thread, then the live
//! demos a few at a time, so the window opens at once and says how far
//! along it is.

use {
    super::{
        Component, DEMO, Slot, Workspace,
        incremental::{Catalogue, PreparedCatalogue, with_deep_stack},
        load::catalogue_without_previews,
    },
    crate::{
        Roots, Rules, Stylesheet,
        component::{Library, LibrarySnapshot, later::Later},
        vm::PreviewCache,
    },
    std::{
        collections::VecDeque,
        path::Path,
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, Instant},
    },
};

/// How far the Components window's content is loaded.
#[derive(Default)]
pub(super) struct Gallery {
    /// The previews and demos were not loaded with the rest, being hidden:
    /// they load when shown.
    pub(super) stale: bool,
    /// How many components the job under way has drawn.
    drawn: Option<Arc<AtomicUsize>>,
    /// The components whose demos are still to load.
    demos: VecDeque<String>,
}

/// Every component to describe and draw, for a thread of its own: no Luau
/// state crosses threads.
pub struct CatalogueJob {
    owner: Arc<AtomicUsize>,
    /// The load it was made for: the next may read other files.
    revision: usize,
    roots: Roots,
    library: LibrarySnapshot,
    stylesheet: Stylesheet,
    compiled: PreviewCache,
    drawn: Arc<AtomicUsize>,
}

impl CatalogueJob {
    /// `None` only when no thread could start.
    pub fn run(self) -> Option<PreparedCatalogue> {
        with_deep_stack(|| {
            self.compiled.install();
            let library = Library::from_snapshot(self.library.clone());
            let mut entries = library.catalogue_counted(&self.stylesheet, &self.drawn);
            Workspace::read_demos(&self.roots, &mut entries);
            PreparedCatalogue(Box::new(Catalogue {
                owner: self.owner,
                revision: Some(self.revision),
                library: self.library,
                stylesheet: self.stylesheet,
                entries,
                compiled: library.preview_cache(),
            }))
        })
    }
}

impl Workspace {
    /// The file of the component `name`, whether it has loaded or waits.
    pub fn component_path(&self, name: &str) -> Option<&Path> {
        self.library.file(name)
    }

    /// A component's live preview, and the module name its controls send
    /// from.
    pub fn demo(&self, component: &str) -> Option<(&str, &Slot)> {
        self.demos
            .get_key_value(&format!("{DEMO}{component}"))
            .map(|(name, slot)| (name.as_str(), slot))
    }

    /// Loads the components whose classes views drew since the last call,
    /// and lays their styles under the others. Call it before painting.
    pub fn describe_drawn(&mut self) {
        let Some(mut names) = self.stylesheet.names().later.take() else {
            return;
        };
        for component in &self.components {
            names.remove(&component.name);
        }
        if names.is_empty() {
            return;
        }
        let started = Instant::now();
        let names: Vec<String> = names.into_iter().collect();
        self.components.extend(catalogue_without_previews(
            &self.library,
            &self.stylesheet,
            &names,
        ));
        // The order they layer in, as if all had loaded at once.
        self.components.sort_by(|a, b| a.name.cmp(&b.name));
        self.apply_component_rules();
        tracing::debug!(target: "moonframe::perf", elapsed = ?started.elapsed(), ?names,
            "components loaded for what is drawn");
    }

    /// What to run on another thread before the Components window has
    /// something to show, for [`Self::show_catalogue`]; `None` when it has,
    /// or while `style.luau` has an error: the look the app keeps then is not
    /// what the job would read, so it is loaded in place.
    pub fn catalogue_job(&mut self) -> Option<CatalogueJob> {
        if self.demos_shown || !self.gallery.stale || self.style_error.is_some() {
            return None;
        }
        let drawn = Arc::new(AtomicUsize::new(0));
        self.gallery.drawn = Some(drawn.clone());
        // As `style.luau` alone makes it: the components' rules, which grow
        // meanwhile, are what the job reads anew.
        let mut stylesheet = (*self.stylesheet).clone();
        stylesheet.components = Rules::default();
        stylesheet.wait_for(Later::NONE);
        Some(CatalogueJob {
            owner: self.shell_generation.clone(),
            revision: self.shell_generation.load(Ordering::Relaxed),
            roots: self.roots.clone(),
            library: self.library.snapshot(),
            stylesheet,
            compiled: self.library.preview_cache(),
            drawn,
        })
    }

    /// Whether a [`CatalogueJob`] is under way.
    pub fn preparing_catalogue(&self) -> bool {
        self.gallery.drawn.is_some()
    }

    /// How many of the components the window can show, of how many, while
    /// some cannot.
    pub fn catalogue_progress(&self) -> Option<(usize, usize)> {
        let drawn = self.gallery.drawn.as_ref()?;
        Some((drawn.load(Ordering::Relaxed), self.library.names().len()))
    }

    /// Gives up on the job under way: the window closed.
    pub fn drop_catalogue(&mut self) {
        self.gallery.drawn = None;
    }

    /// Shows what a [`CatalogueJob`] made. False if the app has changed
    /// since, when another is needed. The demos follow, `first`'s ahead of
    /// the others: call [`Self::load_more_demos`] until none is left.
    pub fn show_catalogue(&mut self, prepared: PreparedCatalogue, first: &str) -> bool {
        self.gallery.drawn = None;
        if self.demos_shown {
            return true;
        }
        let rules = std::mem::take(&mut Rc::make_mut(&mut self.stylesheet).components);
        let Some(components) = prepared.take_if_current(self) else {
            Rc::make_mut(&mut self.stylesheet).components = rules;
            return false;
        };
        self.components = components;
        Rc::make_mut(&mut self.stylesheet).wait_for(Later::NONE);
        self.apply_component_rules();
        self.demos_shown = true;
        self.gallery.demos = self
            .components
            .iter()
            .map(|component| component.name.clone())
            .collect();
        self.show_demo_next(first);
        true
    }

    /// Has the component `name`'s demo load before the others that wait.
    pub fn show_demo_next(&mut self, name: &str) {
        let demos = &mut self.gallery.demos;
        if let Some(at) = demos.iter().position(|waiting| waiting == name)
            && let Some(name) = demos.remove(at)
        {
            demos.push_front(name);
        }
    }

    /// Loads demos for about `limit`, at least one, and says whether any is
    /// left.
    pub fn load_more_demos(&mut self, limit: Duration) -> bool {
        if !self.demos_shown || self.gallery.demos.is_empty() {
            return false;
        }
        let started = Instant::now();
        while let Some(name) = self.gallery.demos.pop_front() {
            if let Some(component) = self.component_at(&name) {
                let component = self.components[component].clone();
                self.load_demo(&component);
            }
            if started.elapsed() >= limit {
                break;
            }
        }
        let left = !self.gallery.demos.is_empty();
        if !left {
            self.gallery.stale = false;
        }
        self.redraw();
        left
    }

    fn component_at(&self, name: &str) -> Option<usize> {
        self.components
            .binary_search_by(|component| component.name.as_str().cmp(name))
            .ok()
    }

    /// Loads `component`'s demo, keeping its state if it was loaded before.
    /// Returns the name it runs under.
    pub(super) fn load_demo(&mut self, component: &Component) -> Option<String> {
        let demo = component.demo.as_ref()?;
        let name = format!("{DEMO}{}", component.name);
        let slot = self.demos.entry(name.clone()).or_default();
        slot.load_source(&name, &demo.source, demo.path.as_deref(), &self.library);
        Some(name)
    }

    /// Every demo loads with the components from now on: none waits.
    pub(super) fn all_demos_loaded(&mut self) {
        self.gallery = Gallery::default();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
