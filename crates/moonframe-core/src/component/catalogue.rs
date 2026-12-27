//! Evaluate independent components in fresh sandboxes. Keep the original
//! source order for diagnostics, style layering and gallery entries.
use {
    crate::{
        Component, Stylesheet,
        component::{Library, Source},
        vm::{CachedChunk, MAX_COMPILED},
    },
    std::{
        sync::atomic::{AtomicUsize, Ordering},
        thread,
    },
};

struct Job<'a> {
    name: &'a str,
    source: &'a Source,
    cached: Option<CachedChunk<'a>>,
    result: Option<Component>,
}

impl Job<'_> {
    fn run(&mut self, library: &Library, sheet: &Stylesheet) {
        if let Some(cached) = self.cached.take() {
            cached.install();
        }
        self.result = Some(library.entry(self.name, self.source, sheet));
        self.cached = self.source.text.as_deref().ok().and_then(CachedChunk::get);
    }
}

impl Library {
    pub(crate) fn catalogue(&self, sheet: &Stylesheet) -> Vec<Component> {
        self.catalogue_counted(sheet, &AtomicUsize::new(0))
    }

    /// The same, adding to `done` after each component.
    pub(crate) fn catalogue_counted(
        &self,
        sheet: &Stylesheet,
        done: &AtomicUsize,
    ) -> Vec<Component> {
        let entry = |library: &Self, name: &str, source: &Source| {
            let entry = library.entry(name, source, sheet);
            done.fetch_add(1, Ordering::Relaxed);
            entry
        };
        // Amortize worker setup, cap simultaneous preview VMs, and never
        // hold more compiled jobs than the calling thread's cache can fit.
        let limit = (self.sources.len() / 24).min(8);
        let workers = if limit >= 2 && self.sources.len() <= MAX_COMPILED {
            thread::available_parallelism().map_or(1, |n| n.get().min(limit))
        } else {
            1
        };
        if workers == 1 {
            return self
                .sources
                .iter()
                .map(|(name, source)| entry(self, name, source))
                .collect();
        }
        let mut jobs: Vec<_> = self
            .sources
            .iter()
            .map(|(name, source)| Job {
                name,
                source,
                cached: None,
                result: None,
            })
            .collect();
        // Only workers need to import code. Each constructs its own Fluent
        // memoizers from the same snapshot and a fresh VM for every entry.
        let size = jobs.len().div_ceil(workers);
        thread::scope(|scope| {
            let (local, rest) = jobs.split_at_mut(size);
            let mut handles = Vec::new();
            for batch in rest.chunks_mut(size) {
                for job in batch.iter_mut() {
                    job.cached = job.source.text.as_deref().ok().and_then(CachedChunk::get);
                }
                let snapshot = self.snapshot();
                if let Ok(handle) = thread::Builder::new().spawn_scoped(scope, move || {
                    let library = Library::from_snapshot(snapshot);
                    for job in batch {
                        job.run(&library, sheet);
                        done.fetch_add(1, Ordering::Relaxed);
                    }
                }) {
                    handles.push(handle);
                }
            }
            for job in local {
                job.result = Some(entry(self, job.name, job.source));
            }
            for handle in handles {
                if handle.join().is_err() {
                    tracing::warn!("catalogue worker stopped, completing missing previews locally");
                }
            }
        });
        jobs.into_iter()
            .map(|job| {
                // Keep the caller's cache warm for demos and live imports.
                if let Some(cached) = job.cached {
                    cached.install();
                }
                // A failed thread launch leaves its batch for this thread.
                job.result
                    .unwrap_or_else(|| entry(self, job.name, job.source))
            })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            Corners, Node, Part, Roots, SHELL, Stylesheet, Workspace, component::Library,
            vm::CachedChunk,
        },
        std::{fs, path::Path},
    };

    #[test]
    fn watcher_seeds_only_exact_sources_on_a_fresh_thread() {
        let dir = tempfile::tempdir().unwrap();
        let source = "return component {build=function() return ui.text 'first' end}";
        let file = dir.path().join("item.luau");
        fs::write(&file, source).unwrap();
        let lib = Library::read([("item".to_owned(), file)].into());
        let _ = lib.catalogue(&Stylesheet::default());
        let seed = lib.preview_cache();
        std::thread::spawn(move || {
            assert!(CachedChunk::get(source).is_none());
            seed.install();
            assert!(CachedChunk::get(source).is_some());
            assert!(CachedChunk::get(&source.replace("first", "second")).is_none());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn toolbox_matches_serial_entries_and_keeps_imports_warm() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
        let lib = Library::read(Roots::new([root]).entries("components", "luau"));
        let sheet = Stylesheet::default();
        let first = lib.catalogue(&sheet);
        assert_eq!(first.len(), lib.sources.len());
        for (name, source) in lib.sources.iter() {
            let text = source.text.as_deref().unwrap();
            assert!(CachedChunk::get(text).is_some(), "{name} was not cached");
        }
        let serial: Vec<_> = lib
            .sources
            .iter()
            .map(|(name, source)| lib.entry(name, source, &sheet))
            .collect();
        for (got, expected) in first.iter().zip(&serial) {
            assert_eq!(got, expected, "{}", expected.name);
        }
        assert_eq!(lib.catalogue(&sheet), serial);
    }

    #[test]
    fn fresh_sandboxes_keep_first_draw_rules_kinds_words_and_demo() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let components = root.join("components");
        fs::create_dir(&components).unwrap();
        fs::create_dir_all(root.join("locales/en-US")).unwrap();
        fs::write(root.join("locales/en-US/main.ftl"), "ready = Ready\n").unwrap();
        fs::write(
            root.join("main.luau"),
            r#"return mod {view=function(_, app)
            return ui.row { class="probe", ui.text(app.kinds[1].title) }
        end}"#,
        )
        .unwrap();
        for i in 0..64 {
            fs::write(
                components.join(format!("c{i:02}.luau")),
                format!(
                    r#"
                assert(seen == nil and loadstring == nil and require == nil)
                seen = {i}
                return component {{
                    styles={{[".probe"]={{ radius=2 }}}},
                    build=function() return ui.text(ui.t("ready")) end,
                }}"#
                ),
            )
            .unwrap();
        }
        let last = components.join("last.luau");
        let source = r#"return component {
            title=ui.t("ready"), tab={props={}}, example={text="example"},
            styles={[".probe"]={radius=7}},
            build=function(p) return ui.text(p.text) end,
        }"#;
        fs::write(&last, source).unwrap();
        let mut ws = Workspace::open_for_window(root, false, None, Default::default());
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let slot = ws.slot(SHELL).unwrap();
        let Some(Node::Stack(row)) = slot.view() else {
            panic!("missing shell row")
        };
        assert!(matches!(&row.children[0], Node::Text(text) if text.text=="Ready"));
        assert_eq!(
            ws.stylesheet()
                .resolve(Part::Row, &row.look, false, slot.rules())
                .base
                .radius,
            Some(Corners::all(7.0))
        );
        assert!(ws.demo("last").is_none());
        ws.show_demos(true);
        let (_, demo) = ws.demo("last").unwrap();
        assert!(matches!(demo.view(), Some(Node::Text(text)) if text.text=="example"));
        fs::write(&last, source.replace("example\"", "changed\"")).unwrap();
        ws.reload();
        assert!(
            matches!(ws.demo("last").unwrap().1.view(), Some(Node::Text(text)) if text.text=="changed")
        );
    }

    #[test]
    fn failures_stay_with_their_own_source_in_catalogue_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let components = root.join("components");
        fs::create_dir(&components).unwrap();
        for i in 0..64 {
            let source = match i % 4 {
                0 => "return component {build=function() error('bad preview') end}",
                1 => "return component {build=function() return ui.text 'ok' end}",
                2 => "return component {",
                _ => "local missing = use 'absent'",
            };
            fs::write(components.join(format!("c{i:02}.luau")), source).unwrap();
        }
        let lib = Library::read(Roots::new([root.to_owned()]).entries("components", "luau"));
        let sheet = Stylesheet::default();
        let got = lib.catalogue(&sheet);
        assert_eq!(got.len(), lib.sources.len());
        for (i, (entry, (name, source))) in got.iter().zip(lib.sources.iter()).enumerate() {
            assert_eq!(entry, &lib.entry(name, source, &sheet));
            assert_eq!(entry.preview.is_ok(), i % 4 == 1);
        }
    }
}
