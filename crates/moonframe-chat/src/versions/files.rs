//! A window's files, taken whole and put back whole.

use {
    crate::export::save,
    std::{
        collections::BTreeMap,
        fs,
        io::{self, Write as _},
        path::Path,
    },
};

/// Without it a folder is no window.
pub(crate) const MAIN: &str = "main.luau";
/// Private requirements travel only with local snapshots.
pub(crate) const SPEC: &str = "APP.md";
/// What a saved UI is called and keeps, in its folder: no file of the window.
pub(super) const RECORD: &str = "saved.json";
/// The most files a window has, and bytes of all of them.
pub(super) const MAX_FILES: usize = 256;
pub(super) const MAX_ALL: u64 = 60 << 20;
/// How deep its folders go: `components/` and one more.
const DEPTH: usize = 2;

/// A local requirements file must never alias a different document.
pub(crate) fn regular_spec(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(meta) != 1 {
        return false;
    }
    meta.is_file()
}

/// By their path in the window's folder, with `/`.
pub(crate) type Files = BTreeMap<String, Vec<u8>>;

/// The files in `folder`, none hidden and no link followed; `None` while there
/// is no window. One too large is not kept in part.
pub(super) fn read(folder: &Path) -> Result<Option<Files>, String> {
    let mut files = Files::new();
    let mut left = MAX_ALL;
    match gather(folder, "", DEPTH, &mut left, &mut files) {
        Ok(()) => Ok(files.contains_key(MAIN).then_some(files)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", folder.display())),
    }
}

fn gather(
    folder: &Path,
    within: &str,
    deeper: usize,
    left: &mut u64,
    files: &mut Files,
) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // One being written is another's.
        if name.starts_with('.') || name.ends_with(".partial") {
            continue;
        }
        let path = format!("{within}{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() && deeper > 0 {
            gather(&entry.path(), &format!("{path}/"), deeper - 1, left, files)?;
        } else if kind.is_file() && path != RECORD {
            let meta = entry.metadata()?;
            if path == SPEC && !regular_spec(&meta) {
                continue;
            }
            let size = meta.len();
            *left = left
                .checked_sub(size)
                .filter(|_| files.len() < MAX_FILES)
                .ok_or_else(|| io::Error::other("the window is too large to keep"))?;
            files.insert(path, fs::read(entry.path())?);
        }
    }
    Ok(())
}

/// Makes `folder` hold `files` and no other of a window's: `main.luau` last,
/// so what it uses is there when the app reads it. A window's agent writes there
/// too, so one with a link for a folder is refused: it may lead anywhere.
pub(crate) fn write(folder: &Path, files: &Files) -> Result<(), String> {
    let failed = |error: io::Error| format!("{}: {error}", folder.display());
    let before = read(folder)?.unwrap_or_default();
    // The files to delete were found without following any link.
    for name in files.keys() {
        unlinked(folder, name).map_err(failed)?;
    }
    let main_last = files
        .iter()
        .filter(|(name, _)| *name != MAIN)
        .chain(files.get_key_value(MAIN));
    for (name, bytes) in main_last {
        if before.get(name) != Some(bytes) {
            put(&folder.join(name), bytes).map_err(failed)?;
        }
    }
    for name in before.keys().filter(|name| !files.contains_key(*name)) {
        fs::remove_file(folder.join(name)).map_err(failed)?;
    }
    Ok(())
}

/// A visual edit only replaces existing files. Check the full baseline after
/// staging history, then check each affected file at the point of replacement.
/// If publication fails, leave independent edits alone when rolling back.
pub(super) fn replace_edits<T>(
    folder: &Path,
    before: &Files,
    after: &Files,
    publish: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if before.keys().ne(after.keys()) || read(folder)?.as_ref() != Some(before) {
        return Err("This window changed while checking it.".into());
    }
    let mut replaced = Vec::new();
    let result = (|| {
        for (name, new) in after
            .iter()
            .filter(|(name, _)| *name != MAIN)
            .chain(after.get_key_value(MAIN))
        {
            let old = before.get(name).ok_or("Missing original file")?;
            if old == new {
                continue;
            }
            let path = folder.join(name);
            unlinked(folder, name).map_err(|e| e.to_string())?;
            if fs::read(&path).as_ref().ok() != Some(old) {
                return Err(format!("{name} changed during Apply."));
            }
            put(&path, new).map_err(|error| format!("{name}: {error}"))?;
            replaced.push((name, old, new));
        }
        if read(folder)?.as_ref() != Some(after) {
            return Err("The window changed during Apply.".into());
        }
        publish()
    })();
    let Err(error) = result else {
        return result;
    };
    let mut failures = Vec::new();
    for (name, old, new) in replaced.into_iter().rev() {
        let path = folder.join(name);
        if unlinked(folder, name).is_err()
            || fs::read(&path).as_ref().ok() != Some(new)
            || put(&path, old).is_err()
        {
            failures.push(name.as_str());
        }
    }
    if failures.is_empty() {
        return Err(error);
    }
    Err(format!(
        "{error} Could not restore {}. Check version history.",
        failures.join(", ")
    ))
}

/// Fails when `folder`, or one that `name` is in below it, is a link.
fn unlinked(folder: &Path, name: &str) -> io::Result<()> {
    let within = Path::new(name).parent().unwrap_or(Path::new(""));
    let mut path = folder.to_owned();
    let mut parts = within.components();
    loop {
        match fs::symlink_metadata(&path) {
            Ok(kind) if kind.is_symlink() => {
                return Err(io::Error::other("a folder of the window is a link"));
            },
            Ok(_) => {},
            // Nor is there anything in it.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
        match parts.next() {
            Some(part) => path.push(part),
            None => return Ok(()),
        }
    }
}

/// Writes the file `path` whole, with the folders it is in.
pub(super) fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    save(path, |mut file| {
        file.write_all(bytes)?;
        Ok(file)
    })
}
