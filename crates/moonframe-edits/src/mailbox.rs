//! Where the `edit` provider and `moonframe mcp edit` meet: a folder. The
//! provider writes the edit there as it changes (`current.json`) and reads
//! the agent's requests from `inbox/`, answering each beside it; neither
//! waits for the other to be running.
//!
//! An agent may only ask what a user's click may: apply operations, undo,
//! redo, move the playhead, choose clips. Opening, loading and saving
//! files stay the app's.

use {
    serde_json::Value,
    std::{
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    },
};

/// The keys a request from the inbox may carry.
pub(crate) const ALLOWED: &[&str] = &[
    "apply",
    "by",
    "label",
    "mark_playhead",
    "redo",
    "seek",
    "select",
    "split_playhead",
    "undo",
];
/// The most requests read in one look, so a flood cannot hold the provider.
const MOST: usize = 32;
/// The largest request read: room for a step of operations (at most
/// `moonframe_edit::ops::MOST_OPS`) and no more.
pub(crate) const MOST_REQUEST: u64 = 1 << 20;
/// The largest shared edit read (`current.json`): an edit of the most
/// clips with room to spare.
pub(crate) const MOST_SHARED: u64 = 32 << 20;

/// The folder this app's provider listens in, once it has started.
static CURRENT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Where the agents this app starts reach its edit: its provider's folder,
/// else the one it will take ([`own_dir`]).
pub fn current_dir() -> PathBuf {
    CURRENT
        .lock()
        .ok()
        .and_then(|dir| dir.clone())
        .unwrap_or_else(own_dir)
}

pub(crate) fn set_dir(dir: &Path) {
    if let Ok(mut current) = CURRENT.lock() {
        *current = Some(dir.to_owned());
    }
}

/// This app's own folder under [`default_dir`], by its process, so two
/// apps open at once never share an inbox.
pub fn own_dir() -> PathBuf {
    default_dir().join(format!("app-{}", std::process::id()))
}

/// For an agent the app did not start, which names no folder: the app
/// folder whose edit changed last, else [`default_dir`].
pub fn latest_dir() -> PathBuf {
    let root = default_dir();
    let newest = std::fs::read_dir(&root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let changed = std::fs::metadata(entry.path().join("current.json"))
                .ok()?
                .modified()
                .ok()?;
            Some((changed, entry.path()))
        });
    newest
        .max_by_key(|(changed, _)| *changed)
        .map_or(root, |(_, dir)| dir)
}

/// The folder app folders go in: `$MOONFRAME_EDIT`, else the cache
/// folder's `moonframe/edit`.
pub fn default_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("MOONFRAME_EDIT").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    cache.join("moonframe").join("edit")
}

pub(crate) fn inbox(dir: &Path) -> PathBuf {
    dir.join("inbox")
}

/// Writes `value` to `path` whole: beside it first, then in its place.
/// The edit, its captions and media paths, and an agent's requests are this
/// user's alone: folders 0700, files 0600.
pub(crate) fn write(path: &Path, value: &Value) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(parent)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".writing");
    let temp = PathBuf::from(temp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp)?;
    file.write_all(value.to_string().as_bytes())?;
    drop(file);
    std::fs::rename(&temp, path)
}

pub(crate) fn read(path: &Path, most: u64) -> Option<Value> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > most {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// The requests waiting, oldest first: `(name, request)`. A file that is
/// no request is answered as one that failed.
pub(crate) fn waiting(dir: &Path) -> Vec<(String, Option<Value>)> {
    let Ok(entries) = std::fs::read_dir(inbox(dir)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".json") && !n.ends_with(".reply.json") && is_name(n))
        .collect();
    names.sort();
    names.truncate(MOST);
    names
        .into_iter()
        .map(|name| {
            let path = inbox(dir).join(&name);
            let request = read(&path, MOST_REQUEST);
            let _ = std::fs::remove_file(&path);
            (name, request)
        })
        .collect()
}

/// Answers the request `name` (`x.json` is answered in `x.reply.json`).
pub(crate) fn answer(dir: &Path, name: &str, reply: &Value) {
    let stem = name.trim_end_matches(".json");
    let _ = write(&inbox(dir).join(format!("{stem}.reply.json")), reply);
}

/// A request's file name: letters, digits, `-` and `_`, then `.json`.
pub(crate) fn is_name(name: &str) -> bool {
    let stem = name.trim_end_matches(".json");
    !stem.is_empty()
        && stem.len() <= 80
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !stem.contains("..")
}

/// A name for a new request, in time order.
pub(crate) fn fresh_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{nanos:024}-{}", std::process::id())
}
