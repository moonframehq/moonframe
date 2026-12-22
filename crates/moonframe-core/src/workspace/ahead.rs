//! Reading the files of other layers off the main thread, before the app is
//! laid over them.

use {
    super::{Workspace, scope},
    crate::{
        Roots,
        component::Library,
        disk::{self, Answers},
        words::Words,
    },
    std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

/// The files of some layers, as they were read.
pub struct ReadAhead {
    roots: Roots,
    answers: Answers,
    /// The workspace it was read for, and how often that had loaded.
    generation: Arc<AtomicUsize>,
    revision: usize,
}

impl ReadAhead {
    pub fn roots(&self) -> &Roots {
        &self.roots
    }
}

impl Workspace {
    /// Reads all that [`Workspace::set_roots`] would for the roots given.
    /// Run what this returns off the main thread; it runs no Luau.
    pub fn reader(&self) -> impl FnOnce(Roots) -> ReadAhead + Send + 'static {
        let (languages, demos) = (self.languages.clone(), self.demos_shown);
        let generation = self.shell_generation.clone();
        let revision = generation.load(Ordering::Relaxed);
        move |roots| {
            let answers = disk::record(|| {
                for path in roots.files("style.luau") {
                    let _ = disk::read(&path);
                }
                Words::read(&roots, &languages);
                Library::read(roots.entries("components", "luau"));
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
            ReadAhead {
                roots,
                answers,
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
        disk::replay(ahead.answers, || self.set_roots(ahead.roots));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{Roots, Workspace},
        std::{fs, path::Path},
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
        let mut workspace = Workspace::open(app.path(), false);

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
