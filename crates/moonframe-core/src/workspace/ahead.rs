//! Reading the files of other layers off the main thread, before the app is
//! laid over them.

use {
    super::{Workspace, incremental::with_deep_stack, load::catalogue_without_previews, scope},
    crate::{
        Component, Roots, Stylesheet,
        component::{Library, LibrarySnapshot},
        disk::{self, Answers},
        vm::PreviewCache,
        words::Words,
    },
    std::{
        path::Path,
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
    compiled: PreviewCache,
}

impl Described {
    fn read(roots: &Roots, library: LibrarySnapshot, compiled: &PreviewCache) -> Option<Self> {
        compiled.install();
        let stylesheet = Workspace::read_stylesheet(roots).ok()?;
        let names: Vec<String> = roots.entries("components", "luau").into_keys().collect();
        let read = Library::from_snapshot(library.clone());
        Some(Self {
            entries: catalogue_without_previews(&read, &stylesheet, &names),
            compiled: read.preview_cache(),
            library,
            stylesheet,
        })
    }

    /// The components, if `workspace` just loaded the same files. One that
    /// shows its gallery needs their previews too.
    fn take_if_same(self, workspace: &Workspace) -> Option<Vec<Component>> {
        let same = !workspace.demos_shown
            && workspace.style_error.is_none()
            && self.stylesheet == *workspace.stylesheet
            && workspace.library.matches_snapshot(&self.library);
        same.then(|| {
            self.compiled.install();
            self.entries
        })
    }
}

impl ReadAhead {
    pub fn roots(&self) -> &Roots {
        &self.roots
    }

    /// What each file it will load from held; none where it could not be read.
    pub fn texts(&self) -> impl Iterator<Item = (&Path, Option<&[u8]>)> {
        self.answers.texts()
    }
}

impl Workspace {
    /// Reads all that [`Workspace::set_roots`] would for the roots given,
    /// and describes their components. Run what this returns off the main
    /// thread; it runs no mod.
    pub fn reader(&self) -> impl FnOnce(Roots) -> ReadAhead + Send + 'static {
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
                let read = Library::read(roots.entries("components", "luau"))
                    .with_features(&capabilities)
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
                with_deep_stack(|| Described::read(&roots, library, &compiled)).flatten()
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
        crate::{Roots, Workspace},
        std::{collections::BTreeMap, fs, path::Path},
    };

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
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
