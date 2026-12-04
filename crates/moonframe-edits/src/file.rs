//! Reading and writing an edit as a `.json` file. Only `.json` paths are
//! taken, and only a new file or an edit already there is written, never
//! through a link, so a message cannot have the provider overwrite another
//! file; a save goes to a file beside the target first, then takes its
//! place, so a crash never leaves half an edit.

use {
    moonframe_edit::Document,
    std::path::{Path, PathBuf},
};

/// `~/` made the home folder.
pub(crate) fn expand(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

/// `path` if it is absolute and ends in `.json`.
pub(crate) fn checked(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!("{} is not a full path", path.display()));
    }
    if path.extension().and_then(|e| e.to_str()) != Some("json") {
        return Err(format!("{} is not a .json file", path.display()));
    }
    Ok(path.to_path_buf())
}

/// The largest edit file read, as an edit file may come from anyone: an edit
/// weighs at most `MOST_BYTES` as compact JSON, and a saved one is indented,
/// which takes a few times that at most. What is read is held to the
/// compact bound after.
const MOST_FILE: u64 = 4 * moonframe_edit::ops::MOST_BYTES as u64;

pub(crate) fn read(path: &Path) -> Result<Document, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?
        .len();
    if size > MOST_FILE {
        return Err(format!(
            "{} is {} MB; an edit file is at most {} MB",
            path.display(),
            size >> 20,
            MOST_FILE >> 20
        ));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{} is not JSON: {e}", path.display()))?;
    // Only an edit is opened: any JSON object would read as a document
    // (every key has a default, others are kept), and what is opened is
    // shared with every mod and the app's agents.
    if !value.get("tracks").is_some_and(serde_json::Value::is_array) {
        return Err(format!("{} is not an edit", path.display()));
    }
    // Read from the text, not the value: the empty-list repair Luau tables
    // need would change an app's own empty lists in what is kept.
    let doc = Document::from_json(&text)?;
    doc.within_bounds()
        .map_err(|why| format!("{}: {why}", path.display()))?;
    Ok(doc)
}

/// Whether the file holds an edit: a JSON object with a list of tracks.
/// Every other key of a document has a default, so reading as one is not
/// enough to tell.
fn is_edit(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|value| value.get("tracks").is_some_and(serde_json::Value::is_array))
}

/// Whether `path` may be written: a new file, or an edit already there.
/// A link is never followed, and another kind of `.json` (a settings file,
/// a package manifest) is never replaced by an edit.
fn writable(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot look at {}: {e}", path.display())),
        Ok(meta) if !meta.is_file() => Err(format!("{} is not a plain file", path.display())),
        Ok(_) if !is_edit(path) => Err(format!(
            "{} is not an edit, so it is left as it is",
            path.display()
        )),
        Ok(_) => Ok(()),
    }
}

pub(crate) fn write(path: &Path, doc: &Document) -> Result<(), String> {
    writable(path)?;
    let text = doc.to_json_pretty() + "\n";
    // The user's own: folders made 0700, the file 0600, as the mailbox's.
    if let Some(parent) = path.parent() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(parent)
            .map_err(|e| format!("cannot make {}: {e}", parent.display()))?;
    }
    replace(path, text.as_bytes()).map_err(|e| format!("cannot save {}: {e}", path.display()))
}

/// Puts `bytes` at `path` whole: written first to a file beside it that is
/// made new (never one already there, nor a link someone left), 0600, then
/// moved into place.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(
        ".{}-{}-{nanos}.tmp",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let temp = path.with_file_name(name);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&temp)
        .and_then(|mut file| std::io::Write::write_all(&mut file, bytes))
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}
