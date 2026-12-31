//! Parallel metadata-only component catalogue for live windows whose gallery
//! previews are deferred (`!demos_shown`).
//!
//! Mirrors `component::metadata::catalogue_without_previews` across scoped
//! worker threads (matching `component::catalogue`'s worker budget) while
//! keeping exact `BTreeMap` source order, error messages, OOM retry semantics,
//! and warming the calling thread's compiled bytecode cache.

use {
    crate::{
        Component, Error, Node, Rules, Stylesheet, TabKind,
        component::{COMPONENT_FIELDS, Library},
        read::{Cx, Fields, NO_NAMES, Read as _},
        vm::{self, CachedChunk, Meter},
    },
    mlua::{Lua, Table, Value},
    std::{collections::BTreeMap, path::PathBuf, sync::Arc, thread},
};

struct MetaJob<'a> {
    name: String,
    path: PathBuf,
    source: Option<&'a str>,
    cached: Option<CachedChunk>,
    result: Option<Component>,
}

// Style loading often compiled this already. The cache can only supply
// in-process compiler output for exactly the embedded prelude text.
fn worker_prelude() -> Option<CachedChunk> {
    #[cfg(test)]
    if crate::component::startup::baseline() {
        return None;
    }
    CachedChunk::get(include_str!("../../prelude.luau"))
}

fn workers(count: usize) -> usize {
    let limit = (count / 24).min(8);
    if limit >= 2 && count <= vm::MAX_COMPILED {
        thread::available_parallelism().map_or(1, |n| n.get().min(limit))
    } else {
        1
    }
}

/// Cold, off-thread read-ahead. Compile in parallel, then evaluate the
/// same batches in order here. Interleaving long-lived catalogue entries
/// and bytecode with temporary Luau pages on every worker otherwise pins
/// their heaps even after the workers and their VMs have gone.
pub(in crate::workspace) fn catalogue_for_window(
    library: &Library,
    sheet: &Stylesheet,
    names: &[String],
    modules: &[Arc<str>],
) -> Vec<Component> {
    let workers = workers(names.len());
    let components = names.iter().filter_map(|name| library.source_text(name));
    let sources = modules.iter().chain(components);
    if !vm::compile_ahead(sources, workers) {
        for source in modules {
            vm::compile(source);
        }
        return catalogue_without_previews(library, sheet, names);
    }

    let mut entries = Vec::with_capacity(names.len());
    for batch in names.chunks(names.len().div_ceil(workers)) {
        // Preserve per-batch isolation, cached imports and OOM retries.
        let mut shared = None;
        for name in batch {
            let Some(path) = library.file(name) else {
                continue;
            };
            entries.push(eval_one(library, name, path, sheet, &mut shared));
        }
    }
    entries
}

/// Evaluates `title`, `tab`, and `styles` for every component in `library`,
/// parallelizing across worker threads when the library is large enough to
/// amortize thread setup.
pub(in crate::workspace) fn catalogue_without_previews(
    library: &Library,
    sheet: &Stylesheet,
    names: &[String],
) -> Vec<Component> {
    let items: Vec<(String, PathBuf)> = names
        .iter()
        .filter_map(|name| Some((name.clone(), library.path(name)?)))
        .collect();
    if items.is_empty() {
        return Vec::new();
    }
    let workers = workers(items.len());
    if workers == 1 && names.len() == library.names().len() {
        return library.catalogue_without_previews(sheet);
    }

    let mut jobs: Vec<MetaJob<'_>> = items
        .into_iter()
        .map(|(name, path)| {
            let source = library.loaded_source(&name).map(|(_, text)| text);
            MetaJob {
                name,
                path,
                source,
                cached: None,
                result: None,
            }
        })
        .collect();

    let batch_size = jobs.len().div_ceil(workers);
    thread::scope(|scope| {
        let (local, rest) = jobs.split_at_mut(batch_size);
        let mut handles = Vec::new();
        for batch in rest.chunks_mut(batch_size) {
            for job in batch.iter_mut() {
                job.cached = job.source.and_then(CachedChunk::get);
            }
            let prelude = worker_prelude();
            let snapshot = library.snapshot();
            if let Ok(handle) = thread::Builder::new().spawn_scoped(scope, move || {
                // Install the entire batch before its first definition:
                // an early `use` can import a later job.
                if let Some(prelude) = prelude {
                    prelude.install();
                    for job in batch.iter_mut() {
                        if let Some(cached) = job.cached.take() {
                            cached.install();
                        }
                    }
                }
                let worker_lib = Library::from_snapshot(snapshot);
                let mut shared: Option<(Lua, Meter)> = None;
                for job in batch {
                    // Without a prelude seed, retain the per-job path.
                    if let Some(cached) = job.cached.take() {
                        cached.install();
                    }
                    job.result = Some(eval_one(
                        &worker_lib,
                        &job.name,
                        &job.path,
                        sheet,
                        &mut shared,
                    ));
                    job.cached = job.source.and_then(CachedChunk::get);
                }
            }) {
                handles.push(handle);
            }
        }
        let mut shared: Option<(Lua, Meter)> = None;
        for job in local {
            job.result = Some(eval_one(library, &job.name, &job.path, sheet, &mut shared));
        }
        for handle in handles {
            if handle.join().is_err() {
                tracing::warn!(
                    "metadata catalogue worker stopped, completing missing entries locally"
                );
            }
        }
    });

    let mut fallback: Option<(Lua, Meter)> = None;
    jobs.into_iter()
        .map(|job| {
            if let Some(cached) = job.cached {
                cached.install();
            }
            job.result
                .unwrap_or_else(|| eval_one(library, &job.name, &job.path, sheet, &mut fallback))
        })
        .collect()
}

fn eval_one(
    library: &Library,
    name: &str,
    path: &std::path::Path,
    sheet: &Stylesheet,
    shared: &mut Option<(Lua, Meter)>,
) -> Component {
    let read = describe_meta(library, name, sheet, shared);
    let (title, tab, rules, preview) = match read {
        Ok((title, tab, Ok(rules))) => (title, tab, rules, Ok(Node::Spacer)),
        Ok((title, tab, Err(error))) => (title, tab, Rules::default(), Err(error)),
        Err(error) => (None, None, Rules::default(), Err(error)),
    };
    Component {
        name: name.to_owned(),
        path: path.to_owned(),
        title: title.unwrap_or_else(|| name.to_owned()),
        description: String::new(),
        category: "Other".to_owned(),
        when: String::new(),
        props: BTreeMap::new(),
        icon: None,
        tab,
        demo: None,
        usage: String::new(),
        rules,
        preview,
    }
}

fn describe_meta(
    library: &Library,
    name: &str,
    sheet: &Stylesheet,
    shared: &mut Option<(Lua, Meter)>,
) -> Result<(Option<String>, Option<TabKind>, Result<Rules, Error>), Error> {
    let table = load_in_shared(library, name, shared)?;
    let fields = Fields::read(&Value::Table(table), &Cx::root(&NO_NAMES), &[
        COMPONENT_FIELDS,
    ])?;
    let styles = fields.raw("styles").cloned().unwrap_or(Value::Nil);
    let title = fields.get("title")?;
    let tab = fields.get("tab")?;
    let rules = Option::<Rules>::read(&styles, &Cx::root(sheet.names()).key("styles"))
        .map(Option::unwrap_or_default);
    Ok((title, tab, rules))
}

fn load_in_shared(
    library: &Library,
    name: &str,
    shared: &mut Option<(Lua, Meter)>,
) -> Result<Table, Error> {
    let fresh = shared.is_none();
    if fresh {
        let meter = Meter::default();
        let lua = vm::open("components", &meter, library, vm::MEMORY)?;
        *shared = Some((lua, meter));
    }
    let result = {
        let Some((lua, meter)) = shared.as_ref() else {
            return Err(Error::new("component metadata state missing"));
        };
        meter.reset();
        library.definition(lua, name)
    };
    match result {
        Ok(table) => Ok(table),
        Err(mlua::Error::MemoryError(_)) if !fresh => {
            *shared = None;
            let meter = Meter::default();
            let lua = vm::open("components", &meter, library, vm::MEMORY)?;
            let retry = library.definition(&lua, name);
            match retry {
                Ok(table) => {
                    *shared = Some((lua, meter));
                    Ok(table)
                },
                Err(error) => Err(error.into()),
            }
        },
        Err(error @ mlua::Error::MemoryError(_)) => {
            *shared = None;
            Err(error.into())
        },
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::catalogue_without_previews,
        crate::{Roots, Stylesheet, component::Library, vm::CachedChunk},
        std::{fs, path::Path},
    };

    #[test]
    #[ignore = "release startup timing replay"]
    fn component_startup_replay() {
        use {
            crate::{Workspace, component::startup},
            std::time::Instant,
        };
        startup::compare(|root| {
            let mut ws = Workspace::blank(root.into(), false, None, Default::default(), false);
            let mut marks = Vec::with_capacity(16);
            let start = Instant::now();
            ws.reload_stages(|stage| marks.push((stage, Instant::now())));
            let total = start.elapsed();
            let at = |key| marks.iter().find(|(name, _)| *name == key).unwrap().1;
            let sources = at("sources") - at("style_words");
            let catalogue = at("catalogue") - at("sources");
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
            ([sources, catalogue, total], ws.components().to_vec())
        });
    }

    #[test]
    fn warm_metadata_rechecks_imports_after_same_length_edits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let components = root.join("components");
        fs::create_dir(&components).unwrap();
        fs::write(root.join("style.luau"), "return style {}").unwrap();
        fs::write(
            root.join("main.luau"),
            "return mod {view=function() return ui.text 'ok' end}",
        )
        .unwrap();
        for i in 0..63 {
            fs::write(
                components.join(format!("c{i:02}.luau")),
                "return component {build=function() return ui.text 'ok' end}",
            )
            .unwrap();
        }
        fs::write(components.join("c63.luau"),
            "local leaf = use 'leaf'\nreturn component {title=leaf(), build=function() return ui.text 'ok' end}").unwrap();
        let leaf = components.join("leaf.luau");
        let original = "return component {build=function() return 'first' end}";
        fs::write(&leaf, original).unwrap();
        let mut ws = crate::Workspace::open_for_window(root, false, None, Default::default());
        let check = |ws: &crate::Workspace, title| {
            let entry = ws.components().iter().find(|c| c.name == "c63").unwrap();
            assert_eq!(entry.title, title);
            assert!(entry.preview.is_ok());
        };
        check(&ws, "first");
        assert!(super::worker_prelude().is_some());
        assert!(CachedChunk::get(original).is_some());
        ws.reload();
        check(&ws, "first");
        let edited = original.replace("first", "later");
        assert!(CachedChunk::get(&edited).is_none());
        fs::write(&leaf, &edited).unwrap();
        ws.reload();
        check(&ws, "later");
        assert!(CachedChunk::get(&edited).is_some());
        fs::write(&leaf, "-- feature: absent\n".to_owned() + &edited).unwrap();
        ws.reload();
        assert!(!ws.components().iter().any(|c| c.name == "leaf"));
        assert!(
            ws.components()
                .iter()
                .any(|c| c.name == "c63" && c.preview.is_err())
        );
    }

    #[test]
    fn parallel_metadata_matches_serial_for_toolbox_and_warms_cache() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
        let entries = Roots::new([root]).entries("components", "luau");
        let names: Vec<String> = entries.keys().cloned().collect();
        let lib = Library::read(entries);
        let sheet = Stylesheet::default();
        let parallel = catalogue_without_previews(&lib, &sheet, &names);
        let serial = lib.catalogue_without_previews(&sheet);
        assert_eq!(parallel.len(), serial.len());
        for (got, expected) in parallel.iter().zip(&serial) {
            assert_eq!(got, expected, "mismatch for component `{}`", expected.name);
            if let Some((_, text)) = lib.loaded_source(&expected.name) {
                assert!(
                    CachedChunk::get(text).is_some(),
                    "component `{}` bytecode was not installed on main thread",
                    expected.name
                );
            }
        }
        crate::vm::clear_compiled_cache();
        let cold = super::catalogue_for_window(&lib, &sheet, &names, &[]);
        assert_eq!(parallel, cold);
    }

    #[test]
    fn parallel_metadata_preserves_errors_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let components = dir.path().join("components");
        fs::create_dir(&components).unwrap();
        for i in 0..64 {
            let source = match i % 4 {
                0 => {
                    "return component { title = 'Good', styles = { ['.a'] = { radius = 4 } }, build = function() return ui.text 'ok' end }"
                },
                1 => "return component {",
                2 => {
                    "return component { styles = { ['.bad'] = { radius = 'nope' } }, build = function() return ui.text 'ok' end }"
                },
                _ => {
                    "local missing = use 'absent'\nreturn component { build = function() return ui.text 'ok' end }"
                },
            };
            fs::write(components.join(format!("c{i:02}.luau")), source).unwrap();
        }
        let entries = Roots::new([dir.path().to_owned()]).entries("components", "luau");
        let names: Vec<String> = entries.keys().cloned().collect();
        let lib = Library::read(entries);
        let sheet = Stylesheet::default();
        let parallel = catalogue_without_previews(&lib, &sheet, &names);
        let serial = lib.catalogue_without_previews(&sheet);
        assert_eq!(parallel, serial);
        crate::vm::clear_compiled_cache();
        let cold = super::catalogue_for_window(&lib, &sheet, &names, &[]);
        assert_eq!(parallel, cold);
    }
}
