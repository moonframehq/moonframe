//! Reading the app's files: the stylesheet, the components and their
//! demos, the shell, the mods and the instances.

use {
    super::*,
    crate::{
        component::Demo,
        disk,
        menus::MenuNeed,
        vm::{self, Meter},
    },
    mlua::{Table, Value},
};

impl Workspace {
    /// Reads every module again, adds mods that appeared, drops those that
    /// went, and keeps each module's state across the reload.
    pub fn reload(&mut self) {
        self.reload_stages(|_| {});
    }

    fn reload_stages(&mut self, mark: impl FnMut(&'static str)) {
        self.reload_using(|_| None, mark);
    }

    /// Full watcher reload. Always read current inputs and preserve live state.
    /// Returns whether the background previews could be used.
    pub fn reload_with_catalogue(&mut self, prepared: PreparedCatalogue) -> bool {
        self.reload_using(|workspace| prepared.take_if_current(workspace), |_| {})
    }

    /// Reloads with the components `prepared` has, if it still can.
    pub(super) fn reload_using(
        &mut self,
        prepared: impl FnOnce(&mut Self) -> Option<Vec<Component>>,
        mut mark: impl FnMut(&'static str),
    ) -> bool {
        if self.inert {
            return false;
        }
        static FIRST_LOAD: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        let trace_startup = crate::perf::startup::enabled()
            && !FIRST_LOAD.swap(true, std::sync::atomic::Ordering::Relaxed);
        let startup_mark = |stage: &'static str| {
            if trace_startup {
                crate::perf::startup::mark(stage);
            }
        };
        startup_mark("workspace_load_start");
        let started = Instant::now();
        let before = vm::compile_time();
        self.shell_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.reloading = true;
        self.style_generation += 1;
        self.read_limits();
        self.load_style();
        let (words, problems) = crate::words::Words::read(&self.roots, &self.languages);
        self.words = words;
        self.words_errors = problems;
        mark("style_words");
        startup_mark("workspace_style_words");
        let component_files = self.roots.entries("components", "luau");
        let component_names: Vec<String> = component_files.keys().cloned().collect();
        let packaged = self.roots.packaged_components(&component_files);
        startup_mark("workspace_component_discovery");
        let was_bundled = self.library.bundled_components.clone();
        self.library = Library::read(component_files)
            .with_features(&self.capabilities)
            .with_bundled_components(&self.roots)
            .with_words(self.words.clone());
        mark("sources");
        startup_mark("workspace_sources");
        let ready = prepared(self);
        let reused = ready.is_some();
        self.components = ready.unwrap_or_else(|| {
            if self.demos_shown {
                self.library.catalogue(&self.stylesheet)
            } else {
                catalogue_without_previews(&self.library, &self.stylesheet, &component_names)
            }
        });
        startup_mark("workspace_component_metadata");
        self.apply_component_rules();
        mark("catalogue");
        startup_mark("workspace_catalogue");
        self.load_scopes(packaged);
        self.gallery.stale = !self.demos_shown;
        if self.demos_shown {
            self.load_demos();
        }
        mark("scopes_demos");
        startup_mark("workspace_scopes_demos");
        match self.roots.file("main.luau") {
            Some(_) => {
                let candidates = self.roots.candidates("main.luau");
                self.shell.load_layered(SHELL, &candidates, &self.library);
            },
            None => {
                self.shell.load_error = Some(Error::new(format!("no main.luau in {}", self.roots)));
            },
        }
        mark("shell");
        startup_mark("workspace_shell");
        self.waiting.sources.clear();
        let found = self.roots.folders("mods", "main.luau");
        startup_mark("workspace_mod_discovery");
        for name in found.keys() {
            if !self.mods.contains_key(name) {
                let restored = self.restore(name);
                let slot = self.mods.entry(name.clone()).or_default();
                slot.restored = restored;
                slot.personal = self.personal.as_ref().and_then(|layer| layer.owner(name));
            }
            let (library, scoped) = self.scoped(name);
            let Some(slot) = self.mods.get_mut(name) else {
                continue;
            };
            slot.scoped = scoped;
            if valid_name(name) {
                // Highest layer first, so the folder found above leads.
                let candidates = self.roots.mod_candidates(name);
                if self.defer_entries
                    && !self.strict
                    && slot.module.is_none()
                    && self.roots.loads_on_mount(name)
                    && !scratch(name)
                    && !self.mod_windows.contains_key(name)
                    && let Some(path) = candidates.first()
                    && let Ok(layers) = (candidates.iter())
                        .map(|path| Ok((path.clone(), disk::read_to_string(path)?)))
                        .collect::<std::io::Result<Vec<_>>>()
                {
                    slot.set_source(Some(path.clone()));
                    slot.load_error = None;
                    self.waiting.sources.insert(name.clone(), layers.into());
                } else {
                    slot.load_layered(name, &candidates, &library);
                }
            } else {
                slot.load_error = Some(Error::new(format!(
                    "`{name}` is not a mod name: use a-z, 0-9, - and _, and not `{SHELL}`"
                )));
            }
        }
        self.mods.retain(|name, slot| {
            let keep = found.contains_key(name);
            if !keep {
                slot.stop_desktop_preview();
            }
            keep
        });
        self.sync_menu_mods();
        self.recheck_tabs();
        // Instances run the new source too, keeping their state.
        let keys: Vec<String> = self.instances.keys().cloned().collect();
        for key in keys {
            // Keep the original instance for `leave` when its plugin goes
            // away. A same-named user component must not inherit its state
            // or run its init in the shell before the next render drops it.
            if let Some(mounted) = self.instances.get(&key)
                && let InstanceOf::Component(name) = &mounted.of
                && was_bundled.as_data().get(name).is_some()
                && self
                    .library
                    .bundled_components
                    .as_data()
                    .get(name)
                    .is_none()
                && self.owned_by(&key, SHELL)
            {
                continue;
            }
            self.load_instance(&key);
        }
        mark("mods_instances");
        startup_mark("workspace_mods_instances");
        // Before what the mods ask as they start.
        self.tell_jobs();
        self.settle();
        self.reloading = false;
        self.report_entries();
        mark("settle_report");
        startup_mark("workspace_load_done");
        tracing::debug!(target: "moonframe::perf", elapsed = ?started.elapsed(),
            compile = ?(vm::compile_time() - before), deferred = self.waiting.sources.len(), "workspace loaded");
        reused
    }

    /// Updates each shell menu item's `available` flag from currently loaded mods.
    pub(super) fn sync_menu_mods(&mut self) {
        // Taken out meanwhile: a region is read from the whole workspace.
        let Some(mut module) = self.shell.module.take() else {
            return;
        };
        let items = module.menus_mut().into_iter().flatten();
        for entry in items.flat_map(|menu| &mut menu.items) {
            let crate::MenuEntry::Item(item) = entry else {
                continue;
            };
            item.available = match &item.needs {
                None => true,
                Some(MenuNeed::Mod(name)) => self.mods.contains_key(name),
                Some(MenuNeed::Region(name)) => !self.region(name).is_empty(),
            };
        }
        self.shell.module = Some(module);
    }

    /// Returns true when this demand consumed a deferred source.
    pub(super) fn activate(&mut self, name: &str) -> bool {
        let Some(layers) = self.waiting.sources.remove(name) else {
            return false;
        };
        let started = Instant::now();
        let before = vm::compile_time();
        let (library, _) = self.scoped(name);
        if let Some(slot) = self.mods.get_mut(name) {
            slot.load_layers_read(name, &layers, &library);
            self.waiting.activated.insert(name.to_owned());
            tracing::debug!(target: "moonframe::perf", name, elapsed = ?started.elapsed(),
                compile = ?(vm::compile_time() - before), "entry loaded");
        }
        true
    }

    /// Starts the mod `name` again from `state`, as `init(previous)` gets
    /// it, or from its own `init`, and draws: what a check or a headless
    /// render starts a mod from.
    pub fn restart(&mut self, name: &str, state: Option<Data>) {
        self.waiting.sources.remove(name);
        let (library, scoped) = self.scoped(name);
        let candidates = self.roots.mod_candidates(name);
        let strict = self.strict;
        let Some(slot) = self.mods.get_mut(name) else {
            return;
        };
        slot.stop_desktop_preview();
        *slot = Slot {
            personal: slot.personal.take(),
            restored: state,
            scoped,
            strict,
            ..Slot::default()
        };
        slot.load_layered(name, &candidates, &library);
        self.settle();
    }

    /// Reads every view strictly from now on, as a check does: classes and
    /// states no rule styles are noted.
    pub fn set_strict(&mut self, strict: bool) {
        if self.strict != strict {
            self.strict = strict;
            self.reload();
        }
    }

    /// Loads (or reloads) the instance at `key` from its mod or component.
    pub(super) fn load_instance(&mut self, key: &str) {
        let (library, scoped) = self.scoped(key);
        let Some(mounted) = self.instances.get_mut(key) else {
            return;
        };
        mounted.slot.scoped = scoped;
        match &mounted.of {
            InstanceOf::Mod(name) if scratch(name) => {
                mounted.slot.load_error =
                    Some(Error::new("a scratch window's mod cannot be mounted"));
            },
            InstanceOf::Mod(name) if name == DEVTOOLS => {
                mounted.slot.load_error = Some(Error::new(format!("`{name}` cannot be mounted")));
            },
            InstanceOf::Mod(name) if name == DEVTOOLS_ACTIVITY && mounted.owner != DEVTOOLS => {
                mounted.slot.load_error = Some(Error::new(format!(
                    "`{name}` may only be mounted by `{DEVTOOLS}`"
                )));
            },
            InstanceOf::Mod(name) => {
                let candidates = self.roots.mod_candidates(name);
                if candidates.is_empty() {
                    mounted.slot.load_error = Some(Error::new(format!("no mod named `{name}`")));
                } else {
                    mounted.slot.load_layered(key, &candidates, &library);
                }
            },
            InstanceOf::Component(name) => {
                let name = name.clone();
                mounted.slot.load_component(key, &name, &library);
            },
        }
        self.learn_tab(key);
    }

    /// Reads every layer's `style.luau`, each laid over the ones below it
    /// ([`layer`]); without one the app uses no rules. A broken stylesheet
    /// keeps the previous one, like a broken module.
    fn load_style(&mut self) {
        match Self::read_stylesheet(&self.roots) {
            Ok(sheet) => {
                self.stylesheet = Rc::new(sheet);
                self.style_error = None;
            },
            Err(error) => self.style_error = Some(error),
        }
    }

    pub(super) fn read_stylesheet(roots: &Roots) -> Result<Stylesheet, Error> {
        let files = roots.files("style.luau");
        if files.is_empty() {
            return Ok(Stylesheet::default());
        }
        let meter = Meter::default();
        let lua = vm::open("style", &meter, &Library::default(), vm::SMALL_MEMORY)?;
        let merged = lua.create_table()?;
        for path in &files {
            let within = |error: Error| Error::new(format!("{}: {error}", path.display()));
            let source = disk::read_to_string(path)
                .map_err(|error| Error::new(format!("cannot read: {error}")))
                .map_err(within)?;
            // Each file gets globals of its own and the whole budget,
            // so a package's stylesheet cannot replace `style` for the
            // layers above it.
            meter.reset();
            let value = vm::text(&lua, &source, "style")
                .set_environment(vm::own_globals(&lua)?)
                .eval::<Value>()
                .map_err(|error| within(error.into()))?;
            match value {
                Value::Table(sheet) => layer(&merged, &sheet)?,
                // Reading it says what is wrong.
                other => return Stylesheet::read(&other).map_err(within),
            }
        }
        Stylesheet::read(&Value::Table(merged))
    }

    /// The components loaded: every one, but in a window opened from what
    /// was read ahead ([`Self::open_for_window_read`]) only those it has
    /// needed, until it loads its files again or shows its gallery.
    pub fn components(&self) -> &[Component] {
        &self.components
    }

    pub fn stylesheet(&self) -> &Stylesheet {
        &self.stylesheet
    }

    /// Layers every component's default `styles` into `self.stylesheet`.
    pub(super) fn apply_component_rules(&mut self) {
        let mut rules = Rules::default();
        for component in &self.components {
            rules.layer(&component.rules);
        }
        Rc::make_mut(&mut self.stylesheet).components = rules;
    }

    /// Builds every component's full catalogue entry (with its preview) and
    /// loads its live demo when the Components window opens.
    pub(super) fn load_catalogue_and_demos(&mut self) {
        self.components = self.library.catalogue(&self.stylesheet);
        self.apply_component_rules();
        self.load_demos();
    }

    /// Loads every component's demo, its file or one made from its example,
    /// keeping each one's state across reloads.
    pub(super) fn load_demos(&mut self) {
        Self::read_demos(&self.roots, &mut self.components);
        let mut found = BTreeSet::new();
        for index in 0..self.components.len() {
            let component = self.components[index].clone();
            found.extend(self.load_demo(&component));
        }
        self.demos.retain(|name, _| found.contains(name));
        self.all_demos_loaded();
    }

    /// Gives each component its demo's file, over one made from its example.
    pub(super) fn read_demos(roots: &Roots, components: &mut [Component]) {
        let files = roots.entries("components/demos", "luau");
        for component in components {
            let demo = match files.get(&component.name) {
                Some(path) => match disk::read_to_string(path) {
                    Ok(source) => Some(Demo {
                        source,
                        path: Some(path.clone()),
                    }),
                    Err(error) => {
                        component.preview = Err(Error::new(format!(
                            "cannot read {}: {error}",
                            path.display()
                        )));
                        None
                    },
                },
                None => component.demo.take(),
            };
            component.demo = demo;
        }
    }
}

/// How deep each stylesheet key merges when one layer goes over another:
/// a color or speed replaces the one of its name, and a rule's properties
/// replace those of the same rule, so a user's `panel = { radius = 4 }`
/// keeps the app's panel background, and `mono = { size = 14 }` keeps its
/// family. Any other key replaces the value below.
const MERGED: &[(&str, usize)] = &[
    ("colors", 1),
    ("speeds", 1),
    ("looks", 1),
    ("mono", 1),
    ("rules", 2),
];

/// Lays the stylesheet `sheet` over `merged`.
fn layer(merged: &Table, sheet: &Table) -> mlua::Result<()> {
    for pair in sheet.pairs::<Value, Value>() {
        let (key, value) = pair?;
        let depth = key
            .as_string()
            .and_then(|key| key.to_str().ok())
            .and_then(|key| MERGED.iter().find(|(name, _)| *name == &*key))
            .map_or(0, |(_, depth)| *depth);
        merge(merged, key, value, depth)?;
    }
    Ok(())
}

/// Sets `into[key]` to `value`, merging tables `depth` levels down.
fn merge(into: &Table, key: Value, value: Value, depth: usize) -> mlua::Result<()> {
    match (depth, into.raw_get::<Value>(key.clone())?, value) {
        (1.., Value::Table(below), Value::Table(above)) => {
            for pair in above.pairs::<Value, Value>() {
                let (key, value) = pair?;
                merge(&below, key, value, depth - 1)?;
            }
            Ok(())
        },
        (_, _, value) => into.raw_set(key, value),
    }
}

pub(super) fn valid_name(name: &str) -> bool {
    name != SHELL && crate::entries::module_name(name)
}

mod module_reload;
mod parallel_meta;

pub(super) use parallel_meta::{catalogue_for_window, catalogue_without_previews};

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
