//! Reading the files of other layers off the main thread, before the app is
//! laid over them.

use {
    super::{
        Workspace,
        incremental::with_deep_stack,
        load::{catalogue_for_window, catalogue_without_previews},
        scope,
    },
    crate::{
        Component, Persist, Roots, SHELL, Stylesheet,
        component::{
            Library, LibrarySnapshot,
            later::{self, Later},
        },
        disk::{self, Answers},
        vm::PreviewCache,
        words::Words,
    },
    std::{
        collections::BTreeMap,
        path::Path,
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    },
};

/// The files of some layers, as they were read.
pub struct ReadAhead {
    roots: Roots,
    answers: Answers,
    components: Option<Described>,
    /// The workspace it was read for, and how often that had loaded.
    generation: Arc<AtomicUsize>,
    revision: usize,
}

/// Every component as a window needs it, and what that was made from. No
/// Luau state crosses threads.
struct Described {
    library: LibrarySnapshot,
    stylesheet: Stylesheet,
    entries: Vec<Component>,
    /// The components not among the entries, for a window to load as it
    /// draws what they style.
    later: Later,
    compiled: PreviewCache,
}

impl Described {
    /// Reads every component, or with `lazily` only those a window starts
    /// with, and compiles the modules it starts.
    fn read(
        roots: &Roots,
        library: LibrarySnapshot,
        compiled: &PreviewCache,
        lazily: bool,
    ) -> Option<Self> {
        compiled.install();
        let stylesheet = Workspace::read_stylesheet(roots).ok()?;
        let read = Library::from_snapshot(library.clone());
        let modules: Vec<Arc<str>> = if lazily {
            started(roots)
        } else {
            Vec::new()
        };
        let (names, later) = if lazily {
            later::split(&read, modules.iter().map(|source| &**source))
        } else {
            (read.names().cloned().collect(), Later::NONE)
        };
        let entries = if lazily {
            catalogue_for_window(&read, &stylesheet, &names, &modules)
        } else {
            catalogue_without_previews(&read, &stylesheet, &names)
        };
        Some(Self {
            entries,
            later,
            compiled: read.preview_cache_with(&modules),
            library,
            stylesheet,
        })
    }

    /// The components, if `workspace` just loaded the same files. One that
    /// shows its gallery needs their previews too.
    fn take_if_same(self, workspace: &mut Workspace) -> Option<Vec<Component>> {
        let same = !workspace.demos_shown
            && workspace.style_error.is_none()
            && self.stylesheet == *workspace.stylesheet
            && workspace.library.matches_snapshot(&self.library);
        same.then(|| {
            self.compiled.install();
            Rc::make_mut(&mut workspace.stylesheet).wait_for(self.later);
            self.entries
        })
    }
}

/// The shell's and the mods' sources, less the mods that load only once
/// something mounts them.
fn started(roots: &Roots) -> Vec<Arc<str>> {
    let mods = roots.folders("mods", "main.luau").into_keys();
    mods.filter(|name| !roots.loads_on_mount(name))
        .flat_map(|name| roots.mod_candidates(&name))
        .chain(roots.candidates("main.luau"))
        .filter_map(|path| Some(disk::read_to_string(&path).ok()?.into()))
        .collect()
}

impl ReadAhead {
    /// Reads all that [`Workspace::open_for_window`] would for `roots`, for
    /// [`Workspace::open_for_window_read`]: while the system starts the app,
    /// off the main thread. `capabilities` are the window's.
    pub fn for_window(roots: Roots, capabilities: BTreeMap<String, bool>) -> Self {
        Workspace::unloaded(roots.clone(), false, None, capabilities, false).read_ahead(true)(roots)
    }

    pub fn roots(&self) -> &Roots {
        &self.roots
    }

    /// What each file it will load from held; none where it could not be read.
    pub fn texts(&self) -> impl Iterator<Item = (&Path, Option<&[u8]>)> {
        self.answers.texts()
    }
}

impl Workspace {
    /// Ready to load for the first time.
    pub(super) fn unloaded(
        roots: Roots,
        dark: bool,
        persist: Option<Box<dyn Persist>>,
        capabilities: BTreeMap<String, bool>,
        demos_shown: bool,
    ) -> Self {
        let mut workspace = Self::blank(roots, dark, persist, capabilities, demos_shown);
        workspace.languages = crate::words::requested();
        workspace.shell.restored = workspace.restore(SHELL);
        workspace
    }

    /// [`Workspace::open_for_window`], from files already read.
    pub fn open_for_window_read(
        ahead: ReadAhead,
        dark: bool,
        persist: Option<Box<dyn Persist>>,
        capabilities: BTreeMap<String, bool>,
    ) -> Self {
        let ReadAhead {
            roots,
            answers,
            components,
            ..
        } = ahead;
        let mut workspace = Self::unloaded(roots, dark, persist, capabilities, false);
        disk::replay(answers, || {
            workspace.reload_using(|workspace| components?.take_if_same(workspace), |_| {});
        });
        workspace
    }

    /// Reads all that [`Workspace::set_roots`] would for the roots given,
    /// and describes their components. Run what this returns off the main
    /// thread; it runs no mod.
    pub fn reader(&self) -> impl FnOnce(Roots) -> ReadAhead + Send + 'static {
        self.read_ahead(false)
    }

    fn read_ahead(&self, lazily: bool) -> impl FnOnce(Roots) -> ReadAhead + Send + 'static {
        let (languages, demos) = (self.languages.clone(), self.demos_shown);
        let (capabilities, compiled) = (self.capabilities.clone(), self.library.preview_cache());
        let generation = self.shell_generation.clone();
        let revision = generation.load(Ordering::Relaxed);
        move |roots| {
            let mut library = None;
            let answers = disk::record(|| {
                for path in roots.files("style.luau") {
                    let _ = disk::read(&path);
                }
                let (words, _) = Words::read(&roots, &languages);
                let files = roots.entries("components", "luau");
                for path in roots
                    .packaged_components(&files)
                    .values()
                    .flat_map(BTreeMap::values)
                {
                    let _ = disk::read(path);
                }
                let read = Library::read(files)
                    .with_features(&capabilities)
                    .with_bundled_components(&roots)
                    .with_words(words);
                library = Some(read.snapshot());
                if demos {
                    for path in roots.entries("components/demos", "luau").values() {
                        let _ = disk::read(path);
                    }
                }
                for path in roots.candidates("main.luau") {
                    let _ = disk::read(&path);
                }
                for name in roots.folders("mods", "main.luau").keys() {
                    for path in roots.mod_candidates(name) {
                        let _ = disk::read(&path);
                    }
                }
                for entry in roots.external_entries().values() {
                    scope::revision(entry);
                }
            });
            let components = library.filter(|_| !demos).and_then(|library| {
                with_deep_stack(|| Described::read(&roots, library, &compiled, lazily)).flatten()
            });
            ReadAhead {
                roots,
                answers,
                components,
                generation,
                revision,
            }
        }
    }

    /// Whether nothing was loaded, nor an edit seen, since `ahead` was
    /// asked for: else its files may be older than those shown.
    pub fn is_current(&self, ahead: &ReadAhead) -> bool {
        Arc::ptr_eq(&self.shell_generation, &ahead.generation)
            && ahead.generation.load(Ordering::Relaxed) == ahead.revision
    }

    /// [`Workspace::set_roots`], from files already read.
    pub fn set_roots_read(&mut self, ahead: ReadAhead) {
        let ReadAhead {
            roots,
            answers,
            components,
            ..
        } = ahead;
        disk::replay(answers, || {
            self.set_roots_using(roots, |workspace| components?.take_if_same(workspace));
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{ReadAhead, Roots, SHELL, Workspace},
        std::{collections::BTreeMap, fs, path::Path},
    };

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn a_window_opens_from_what_another_thread_read() {
        let app = tempfile::tempdir().unwrap();
        write(
            app.path(),
            "main.luau",
            "return mod { view = function() return use 'c7' {} end }",
        );
        for index in 0..60 {
            write(
                app.path(),
                &format!("components/c{index}.luau"),
                "return component { title = 'Named', styles = { ['.a'] = { radius = 4 } }, \
                 build = function() return ui.text 'hi' end }",
            );
        }
        let normal = Workspace::open_for_window(app.path(), true, None, BTreeMap::new());
        let roots = Roots::from(app.path());
        let ahead = std::thread::spawn(move || ReadAhead::for_window(roots, BTreeMap::new()))
            .join()
            .unwrap();
        app.close().unwrap();
        let read = Workspace::open_for_window_read(ahead, true, None, BTreeMap::new());
        assert!(read.problems().is_empty(), "{:?}", read.problems());
        // Only the component it uses, as it is with every other.
        let used = normal.components().iter().find(|used| used.name == "c7");
        assert_eq!(read.components(), used.cloned().as_slice());
        assert_eq!(
            read.slot(SHELL).unwrap().view(),
            normal.slot(SHELL).unwrap().view()
        );
    }

    #[test]
    fn layers_read_ahead_load_without_the_disk() {
        let app = tempfile::tempdir().unwrap();
        let shell = r#"return mod { view = function() return ui.region "right" end }"#;
        write(app.path(), "main.luau", shell);
        let mut workspace = Workspace::open_for_window(app.path(), false, None, BTreeMap::new());

        let more = tempfile::tempdir().unwrap();
        write(more.path(), "main.luau", shell);
        // Enough components to be read by several threads at once.
        for index in 0..60 {
            write(
                more.path(),
                &format!("components/c{index}.luau"),
                "return component { build = function() return ui.text 'hi' end }",
            );
        }
        write(more.path(), "locales/en-US/app.ftl", "hello = Hello");
        write(
            more.path(),
            "style.luau",
            "return style { rules = { panel = { opacity = 0.5 } } }",
        );
        write(
            more.path(),
            "mods/late/main.luau",
            r#"return mod { region = "right", view = function() return use "c7" {} end }"#,
        );
        let roots = Roots::new([app.path().to_owned(), more.path().to_owned()]);
        let ahead = workspace.reader()(roots.clone());
        assert_eq!(ahead.roots(), &roots);
        assert_eq!(ahead.components.as_ref().unwrap().entries.len(), 60);
        assert!(workspace.is_current(&ahead));
        more.close().unwrap();
        workspace.set_roots_read(ahead);
        assert_eq!(workspace.components().len(), 60);
        let late = workspace.slot("late").unwrap();
        assert!(late.error().is_none(), "{:?}", late.error());
        assert!(late.view().is_some());
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );

        // Only that load: the next one asks the disk, where they are gone.
        let old = workspace.reader()(roots);
        workspace.reload();
        assert!(workspace.slot("late").is_none());
        assert!(!workspace.is_current(&old));
    }
}
