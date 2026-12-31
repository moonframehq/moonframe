//! A guarded activity's private, window-local data browser. No publication,
//! arbitrary sender, component, caller-provided SQL or path-based page reads.
//! All file work, including refreshing a selection, runs on the native worker.

use {
    crate::{Data, Handle, Native},
    moonframe_providers::{Mods, from_json, given, to_json},
    moonframe_store::data_sources::Snapshot,
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        collections::VecDeque,
        fs::{self, File},
        path::{Path, PathBuf},
    },
};

#[cfg(test)]
mod tests;

const DENIED: &str = "Choose a local file with the Data Sources picker.";
const MISSING: &str = "This source has closed. Choose the file again.";
const MAX_SESSIONS: usize = 4;

pub(super) fn native() -> Box<dyn Native> {
    Box::new(Browser::default())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    // keep-sorted start
    Close {},
    Open {
        path: PathBuf,
    },
    Page {
        table: usize,
        #[serde(default)]
        projection: Vec<usize>,
        #[serde(default)]
        filter: String,
        offset: usize,
        limit: usize,
    },
    Refresh {},
    // keep-sorted end
}

#[derive(Default)]
struct Browser {
    readers: Mods,
    sessions: VecDeque<Session>,
}

struct Session {
    window: u64,
    owner: String,
    path: PathBuf,
    snapshot: Snapshot,
}

impl Native for Browser {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.readers = Mods::from_settings(host.settings(), "readers");
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // No host origin would broadcast a reply to every window.
        let Some(window) = host.origin().window() else {
            return;
        };
        if from.is_empty() && message.get("closed").and_then(Data::as_bool) == Some(true) {
            self.sessions.retain(|session| session.window != window);
            return;
        }
        if !matches!(from, "data-sources" | "data-sources#shown") || !self.readers.allows(from) {
            return;
        }
        let reply = self
            .handle(window, from, message)
            .and_then(|value| from_json(&value).map_err(|_| "This page is too large.".into()))
            .unwrap_or_else(|error| Data::map([("problem", Data::String(error))]));
        host.send(from, reply);
    }
}

impl Browser {
    fn handle(&mut self, window: u64, from: &str, message: Data) -> Result<Value, String> {
        let request: Request =
            serde_json::from_value(to_json(&message)).map_err(|_| "Invalid data request.")?;
        let at = self
            .sessions
            .iter()
            .position(|s| s.window == window && s.owner == from);
        let path = match request {
            Request::Close {} => {
                if let Some(at) = at {
                    self.sessions.remove(at);
                }
                return Ok(json!({"closed":true}));
            },
            Request::Page {
                table,
                projection,
                filter,
                offset,
                limit,
            } => {
                let current = &self.sessions[at.ok_or(MISSING)?];
                return current.page(table, &projection, &filter, offset, limit);
            },
            Request::Refresh {} => self.sessions[at.ok_or(MISSING)?].path.clone(),
            Request::Open { path } => path,
        };
        let (path, snapshot) = picked_snapshot(from, &path)?;
        let session = Session {
            window,
            owner: from.to_owned(),
            path,
            snapshot,
        };
        // A bad selection never replaces the previous working snapshot.
        let first = session.page(1, &[], "", 0, 25)?;
        if let Some(at) = at {
            self.sessions.remove(at);
        }
        self.sessions.push_back(session);
        if self.sessions.len() > MAX_SESSIONS {
            self.sessions.pop_front();
        }
        Ok(first)
    }
}

impl Session {
    fn page(
        &self,
        table: usize,
        projection: &[usize],
        filter: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value, String> {
        let mut page = self
            .snapshot
            .page(table, projection, filter, offset, limit)?;
        page["file"] = self
            .path
            .file_name()
            .ok_or(DENIED)?
            .to_string_lossy()
            .into_owned()
            .into();
        Ok(json!({"page":page}))
    }
}

fn picked_snapshot(owner: &str, path: &Path) -> Result<(PathBuf, Snapshot), String> {
    if !path.is_absolute() {
        return Err(DENIED.into());
    }
    let real = path.canonicalize().map_err(|_| DENIED)?;
    let granted = |p: &Path| given::given(p, |recipient| recipient == owner);
    // The general grant registry also supports folder trees. This reader
    // accepts only individual files and has no folder browser.
    if !granted(&real) || real.parent().is_some_and(granted) {
        return Err(DENIED.into());
    }
    let extension = real
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let csv = match extension.as_str() {
        "csv" => true,
        "db" | "sqlite" | "sqlite3" => false,
        _ => return Err("Choose a .csv, .db, .sqlite or .sqlite3 file.".into()),
    };
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let before = fs::symlink_metadata(&real).map_err(|_| DENIED)?;
    if !before.is_file() {
        return Err(DENIED.into());
    }
    let file = options.open(&real).map_err(|_| DENIED)?;
    let opened = file.metadata().map_err(|_| DENIED)?;
    if !opened.is_file() || real.canonicalize().map_err(|_| DENIED)? != real {
        return Err(DENIED.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let now = fs::symlink_metadata(&real).map_err(|_| DENIED)?;
        let id = (opened.dev(), opened.ino());
        if id != (before.dev(), before.ino()) || id != (now.dev(), now.ino()) {
            return Err(DENIED.into());
        }
    }
    if !csv {
        standalone(&real)?;
    }
    let snapshot = Snapshot::read(&file, csv)?;
    let after = file.metadata().map_err(|_| DENIED)?;
    if opened.len() != after.len() || opened.modified().ok() != after.modified().ok() {
        return Err("The file changed while reading. Refresh or choose it again.".into());
    }
    if !csv {
        standalone(&real)?;
    }
    Ok((real, snapshot))
}

// Do not follow or read a companion file the user never selected.
fn standalone(path: &Path) -> Result<(), String> {
    for suffix in ["-wal", "-journal"] {
        let mut companion = path.as_os_str().to_owned();
        companion.push(suffix);
        match fs::symlink_metadata(companion) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_file() && meta.len() == 0 => continue,
            _ => {
                return Err(
                    "Close the database in other apps or export a standalone SQLite copy first."
                        .into(),
                );
            },
        }
    }
    Ok(())
}
