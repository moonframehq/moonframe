//! The list of a repository that brings none: made from the plugins in its
//! folders. Which there are is told by the names the clone has, and only what
//! they say of themselves is fetched: their manifests at once, then any icons.

use {
    crate::packages::{
        git::runner::Job,
        manifest,
        repositories::{
            MANIFEST, clone,
            index::{DEEPEST, Entry, Index, LARGEST as LARGEST_LIST, MARKS, valid_folder},
        },
    },
    std::{
        collections::BTreeMap,
        fs,
        path::{Path, PathBuf},
    },
};

const ICONS: &[&str] = &["icon.svg", "icon.png"];
/// The most a manifest may hold, in bytes.
const LARGEST: u64 = 256 * 1024;
/// The most plugins looked at.
const MOST: usize = 500;

/// Git's name for the manifest and each icon, by the folder they are in.
type Found<'a> = BTreeMap<&'a str, Vec<(&'a str, &'a str)>>;

/// The list of the plugins with a `moonframe.toml` in the folders of
/// `commit`; `None` if there is none, or it is a package itself.
pub(super) fn list(job: &Job<'_>, clone: &Path, commit: &str) -> Result<Option<String>, String> {
    let files = clone::files(job, clone, commit)?;
    let Some(found) = search(&files) else {
        return Ok(None);
    };
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let own = |folder: &str| scratch.path().join("plugins").join(folder);
    let get = |name: &str, found: &Found, what: &dyn Fn(&str) -> bool| {
        fetch(job, clone, found, what, &scratch.path().join(name), &own)
    };
    get("manifests", &found, &|file| file == MANIFEST)?;
    let mut plugins = found;
    // One that is broken leaves the others.
    plugins.retain(|folder, _| {
        is_plugin(&own(folder)).unwrap_or_else(|problem| {
            tracing::warn!("the plugin {folder} is left out: {problem}");
            false
        })
    });
    // Only now, as a whole app's can be large.
    get("icons", &plugins, &|file| ICONS.contains(&file))?;

    let mut index = Index::default();
    // What icons may take, so that the list stays small enough to read.
    let mut room = LARGEST_LIST / 2;
    for folder in plugins.keys() {
        let entry = Entry::at(folder).and_then(|mut entry| {
            entry.describe(&own(folder), &|_| None)?;
            // As written, with its quotes escaped.
            let size = serde_json::to_string(&entry.icon).map_or(0, |icon| icon.len());
            match room.checked_sub(size) {
                Some(left) => room = left,
                None => entry.icon = None,
            }
            Ok(entry)
        });
        match entry {
            Ok(entry) => index.push(entry)?,
            Err(problem) => tracing::warn!("the plugin {folder} is left out: {problem}"),
        }
    }
    if index.is_empty() {
        return Ok(None);
    }
    index.written().map(Some)
}

/// Fetches the files of `found` that are `wanted`, all at once by way of
/// `flat`, and puts each in the folder `own` says.
fn fetch(
    job: &Job<'_>,
    clone: &Path,
    found: &Found,
    wanted: &dyn Fn(&str) -> bool,
    flat: &Path,
    own: &dyn Fn(&str) -> PathBuf,
) -> Result<(), String> {
    let files: Vec<(&str, &str, &str)> = (found.iter())
        .flat_map(|(folder, files)| {
            files
                .iter()
                .map(move |(file, blob)| (*folder, *file, *blob))
        })
        .filter(|(_, file, _)| wanted(file))
        .collect();
    if files.is_empty() {
        return Ok(());
    }
    // One tree of them all, under names of our own, is one fetch.
    let named = (files.iter().enumerate()).map(|(at, (.., blob))| (at.to_string(), *blob));
    let tree = clone::tree_of(job, clone, named)?;
    clone::checkout(job, clone, &tree, flat)?;
    for (at, (folder, file, _)) in files.iter().enumerate() {
        let own = own(folder);
        fs::create_dir_all(&own)
            .and_then(|()| fs::rename(flat.join(at.to_string()), own.join(file)))
            .map_err(|error| format!("{}: {error}", own.display()))?;
    }
    Ok(())
}

/// Whether the manifest in `own` is a plugin's, not an app's.
fn is_plugin(own: &Path) -> Result<bool, String> {
    let size = fs::metadata(own.join(MANIFEST)).map_err(|error| error.to_string())?;
    if size.len() > LARGEST {
        return Err(format!("{MANIFEST} is over {} KB", LARGEST / 1024));
    }
    Ok(manifest::listed(own)?.is_some())
}

/// The folders with a manifest, none inside another; `None` if the root is a
/// package.
fn search(files: &[(String, String)]) -> Option<Found<'_>> {
    let root = |(path, _): &(String, String)| {
        let first = path.split('/').next().unwrap_or_default();
        MARKS.contains(&first)
    };
    if files.iter().any(root) {
        return None;
    }
    let mut found = Found::new();
    let said = files.iter().filter_map(|(path, blob)| {
        let (folder, file) = path.rsplit_once('/')?;
        (file == MANIFEST || ICONS.contains(&file)).then_some((folder, file, blob.as_str()))
    });
    for (folder, file, blob) in said {
        if folder.split('/').count() <= DEEPEST && valid_folder(folder) {
            found.entry(folder).or_default().push((file, blob));
        }
    }
    found.retain(|_, files| files.iter().any(|(file, _)| *file == MANIFEST));
    let folders: Vec<&str> = found.keys().copied().collect();
    let inside = |folder: &str| {
        let mut around = folder.match_indices('/').map(|(at, _)| &folder[..at]);
        around.any(|around| folders.binary_search(&around).is_ok())
    };
    found.retain(|folder, _| !inside(folder));
    while found.len() > MOST {
        found.pop_last();
    }
    (!found.is_empty()).then_some(found)
}
