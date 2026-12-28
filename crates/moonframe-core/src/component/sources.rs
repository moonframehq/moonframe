//! Read the winning path for each name. Only the I/O is parallel; the
//! caller still applies feature gates and overlays in source order.
use {
    super::Source,
    crate::{Error, style},
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        sync::Arc,
        thread,
    },
};

type Sources = BTreeMap<String, Arc<Source>>;

const COMPONENT: &str = "component";

fn read_text(kind: &str, name: &str, path: &Path) -> Result<Arc<str>, Error> {
    // The name goes into the demo's and usage's Luau as `use "name"`.
    if !style::valid_name(name) {
        return Err(Error::new(format!(
            "{}: a {kind}'s file name is a-z, 0-9, - and _",
            path.display()
        )));
    }
    crate::disk::read_to_string(path)
        .map(Arc::from)
        .map_err(|error| Error::new(format!("cannot read {}: {error}", path.display())))
}

/// `kind` is what a problem with a name calls it: a component or a module.
pub(super) fn serial(
    kind: &'static str,
    files: BTreeMap<String, PathBuf>,
) -> impl Iterator<Item = (String, Arc<Source>)> {
    files.into_iter().map(move |(name, path)| {
        let text = read_text(kind, &name, &path);
        (name, Arc::new(Source { path, text }))
    })
}

struct Job {
    name: String,
    path: PathBuf,
    text: Option<Result<Arc<str>, Error>>,
}

fn fill(batch: &mut [Job]) {
    for job in batch {
        job.text = Some(read_text(COMPONENT, &job.name, &job.path));
    }
}

pub(super) fn read(files: BTreeMap<String, PathBuf>) -> Sources {
    #[cfg(test)]
    if super::startup::baseline() {
        return serial(COMPONENT, files).collect();
    }
    if crate::disk::on_this_thread() {
        return serial(COMPONENT, files).collect();
    }
    // Match the catalogue budget, including the caller. Avoid the system
    // query and job allocation altogether for small libraries.
    let limit = (files.len() / 24).min(8);
    if limit < 2 {
        return serial(COMPONENT, files).collect();
    }
    let workers = thread::available_parallelism().map_or(1, |n| n.get().min(limit));
    if workers == 1 {
        return serial(COMPONENT, files).collect();
    }
    parallel(files, workers)
}

fn parallel(files: BTreeMap<String, PathBuf>, workers: usize) -> Sources {
    let mut jobs: Vec<_> = files
        .into_iter()
        .map(|(name, path)| Job {
            name,
            path,
            text: None,
        })
        .collect();
    let size = jobs.len().div_ceil(workers);
    thread::scope(|scope| {
        let (local, rest) = jobs.split_at_mut(size);
        let mut handles = Vec::new();
        for batch in rest.chunks_mut(size) {
            if let Ok(handle) = thread::Builder::new().spawn_scoped(scope, move || fill(batch)) {
                handles.push(handle);
            }
        }
        fill(local);
        for handle in handles {
            if handle.join().is_err() {
                tracing::warn!("component reader stopped, completing missing reads locally");
            }
        }
    });
    jobs.into_iter()
        .map(|Job { name, path, text }| {
            // A failed launch or interrupted worker leaves empty slots. An
            // actual read error is a completed result and must not be retried.
            let text = text.unwrap_or_else(|| read_text(COMPONENT, &name, &path));
            (name, Arc::new(Source { path, text }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use {
        super::{COMPONENT, parallel, serial},
        crate::{Roots, component::Library},
        std::{collections::BTreeMap, fs, io},
    };

    #[test]
    fn uneven_batches_keep_exact_errors_and_paths() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut files = BTreeMap::new();
        for i in 0..73 {
            let name = format!("c{i:02}");
            let path = dir.path().join(format!("{name}.luau"));
            match i % 5 {
                0 => {},
                1 => fs::write(&path, [0xff])?,
                _ => fs::write(&path, format!("-- {i}"))?,
            }
            files.insert(name, path);
        }
        files.insert("not valid".into(), dir.path().join("missing.luau"));
        let expected = serial(COMPONENT, files.clone()).collect();
        for workers in [2, 3, 8] {
            let got = parallel(files.clone(), workers);
            assert_eq!(got, expected);
            assert!(
                got["not valid"]
                    .text
                    .as_ref()
                    .is_err_and(|e| e.to_string().contains("file name"))
            );
            for name in ["c00", "c01"] {
                assert!(
                    got[name]
                        .text
                        .as_ref()
                        .is_err_and(|e| e.to_string().contains("cannot read"))
                );
            }
        }
        Ok(())
    }

    #[test]
    fn winning_layer_is_filtered_after_read_and_rechecked_on_reload() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let low = dir.path().join("low");
        let high = dir.path().join("high");
        fs::create_dir_all(low.join("components"))?;
        fs::create_dir_all(high.join("components"))?;
        for i in 0..64 {
            fs::write(low.join(format!("components/c{i:02}.luau")), "-- base")?;
        }
        let winner = high.join("components/c61.luau");
        fs::write(&winner, "-- feature: optional\n-- first")?;
        let roots = Roots::new([low, high]);
        let read = || Library::read(roots.entries("components", "luau"));
        let enabled = BTreeMap::from([("optional".to_owned(), true)]);
        let first = read().with_features(&enabled);
        assert_eq!(first.path("c61").as_ref(), Some(&winner));
        assert!(read().with_features(&BTreeMap::new()).path("c61").is_none());
        fs::write(&winner, "-- feature: optional\n-- later")?;
        let later = read().with_features(&enabled);
        assert!(!later.matches_snapshot(&first.snapshot()));
        fs::remove_file(winner)?;
        assert_eq!(read().loaded_source("c61").map(|(_, s)| s), Some("-- base"));
        Ok(())
    }
}
