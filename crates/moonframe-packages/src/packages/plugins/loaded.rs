//! What the app loaded, to tell which code has changed since: loading one
//! plugin again reads them all, so whoever asks for that must say so.

use {
    super::super::{DIR, List, replaced::REPLACES_FILE},
    moonframe_providers::CAPABILITIES_FILE,
    sha2::{Digest as _, Sha256},
    std::{
        collections::BTreeMap,
        fs, io,
        path::{Path, PathBuf},
        time::UNIX_EPOCH,
    },
};

type Print = [u8; 32];

/// A thing of the user's folder that the app loads.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// A package that is on, by its id.
    Package(String),
    /// A file or folder of the user's own, relative to theirs.
    Own(String),
    /// One of the app's own, relative to the app's.
    App(String),
}

/// The files of each [`Source`], as digests. Reading them blocks: call it
/// off the main thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded(BTreeMap<Source, Print>);

impl Loaded {
    /// What is in `own` and the app's own folders, `shipped`, now. Chats' windows are left out: agents write them,
    /// and they load as they are saved.
    pub fn read(own: &Path, shipped: &[PathBuf]) -> Result<Self, String> {
        let mut found = BTreeMap::new();
        for (id, entry) in &List::read(own)?.package {
            if entry.enabled {
                let print = print(&entry.folder(own, id))?;
                found.insert(Source::Package(id.clone()), print);
            }
        }
        for name in own_code(own)? {
            let print = print(&own.join(&name))?;
            found.insert(Source::Own(name), print);
        }
        for folder in shipped {
            for name in own_code(folder)? {
                let mut hasher = Sha256::new();
                let source = Source::App(name.clone());
                // More than one may bring it.
                hasher.update(found.get(&source).copied().unwrap_or_default());
                hasher.update(print(&folder.join(name))?);
                found.insert(source, hasher.finalize().into());
            }
        }
        Ok(Self(found))
    }

    /// What is new or different here since `before`.
    pub fn since(&self, before: &Self) -> Vec<Source> {
        let changed = self
            .0
            .iter()
            .filter(|(of, now)| before.0.get(of) != Some(now));
        changed.map(|(of, _)| of.clone()).collect()
    }

    /// Whether turning `id` on or off since `before` is all that changed: it
    /// may bring packages it needs, and what the user allows is kept.
    pub fn only(&self, id: &str, before: &Self) -> bool {
        self.since(before).iter().all(|source| match source {
            Source::Package(other) => other == id || !before.0.contains_key(source),
            Source::Own(name) => [CAPABILITIES_FILE, REPLACES_FILE].contains(&name.as_str()),
            Source::App(_) => false,
        })
    }
}

/// What the user's folder holds that runs, or says what may.
fn own_code(own: &Path) -> Result<Vec<String>, String> {
    let files = ["main.luau", "style.luau", CAPABILITIES_FILE, REPLACES_FILE];
    let mut names: Vec<String> = (files.into_iter())
        .filter(|name| own.join(name).exists())
        .map(str::to_owned)
        .collect();
    debug_assert!(!names.iter().any(|name| name == DIR));
    for folder in ["components", "mods", "providers"] {
        for entry in entries(&own.join(folder)).map_err(|error| said(&own.join(folder), &error))? {
            let Some(name) = entry.file_name().map(|name| name.to_string_lossy()) else {
                continue;
            };
            let chats = ["window-", "saved-"]
                .iter()
                .any(|kind| name.starts_with(kind));
            if folder != "mods" || !chats {
                names.push(format!("{folder}/{name}"));
            }
        }
    }
    Ok(names)
}

/// What `folder` holds, in order; nothing if it is not there.
fn entries(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let read = match fs::read_dir(folder) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut found = read
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    found.sort();
    Ok(found)
}

fn said(path: &Path, error: &io::Error) -> String {
    format!("{}: {error}", path.display())
}

/// A digest of the file or folder at `path`: every name and byte in it but
/// git's, through links too.
pub(super) fn print(path: &Path) -> Result<Print, String> {
    let mut hasher = Sha256::new();
    add(path, &mut hasher, &mut Vec::new()).map_err(|error| said(path, &error))?;
    Ok(hasher.finalize().into())
}

/// `within` are the folders `path` is in, as they really are.
fn add(path: &Path, hasher: &mut Sha256, within: &mut Vec<PathBuf>) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|kind| kind.is_symlink()) {
        let to = fs::read_link(path)?;
        part(hasher, b"link", to.as_os_str().as_encoded_bytes());
    }
    let kind = match fs::metadata(path) {
        Ok(kind) => kind,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            hasher.update(b"gone");
            return Ok(());
        },
        Err(error) => return Err(error),
    };
    if kind.is_file() {
        part(hasher, b"file", &fs::read(path)?);
        return Ok(());
    }
    // A socket has no bytes to read.
    if !kind.is_dir() {
        return Ok(());
    }
    let real = path.canonicalize()?;
    if within.contains(&real) {
        hasher.update(b"loop");
        return Ok(());
    }
    within.push(real);
    let builds = is_wasm(path);
    hasher.update(b"folder");
    for entry in entries(path)? {
        let Some(name) = entry.file_name().filter(|name| *name != ".git") else {
            continue;
        };
        part(hasher, b"name", name.as_encoded_bytes());
        // The app builds elsewhere: this one is its author's, and large.
        if builds && name == "target" {
            stamp(&entry, hasher)?;
            continue;
        }
        add(&entry, hasher, within)?;
    }
    hasher.update(b"end");
    within.pop();
    Ok(())
}

/// Adds what is in `path` by name, size and time.
fn stamp(path: &Path, hasher: &mut Sha256) -> io::Result<()> {
    let kind = fs::symlink_metadata(path)?;
    part(hasher, b"size", &kind.len().to_le_bytes());
    let since = (kind.modified()?.duration_since(UNIX_EPOCH)).unwrap_or_default();
    part(hasher, b"time", &since.as_nanos().to_le_bytes());
    if !kind.is_dir() {
        return Ok(());
    }
    for entry in entries(path)? {
        let name = entry.file_name().unwrap_or_default();
        part(hasher, b"name", name.as_encoded_bytes());
        stamp(&entry, hasher)?;
    }
    hasher.update(b"end");
    Ok(())
}

/// Adds `bytes` with their length, so no two trees read the same.
fn part(hasher: &mut Sha256, kind: &[u8], bytes: &[u8]) {
    hasher.update(kind);
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

/// Whether `folder` is a provider the app builds: only its sources are its.
fn is_wasm(folder: &Path) -> bool {
    fs::read_to_string(folder.join("provider.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .is_some_and(|table| table.get("kind").and_then(toml::Value::as_str) == Some("wasm"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_change_but_a_chats_window_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let plugin = dir.path().join("tally");
        let write = |path: PathBuf, text: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            plugin.join("mods/tally/main.luau"),
            "return mod { view = function() end }",
        );
        write(
            plugin.join("providers/wasm/provider.toml"),
            "kind = 'wasm'\n",
        );
        super::super::super::link(&own, plugin.to_str().unwrap(), &|_| Ok(())).unwrap();
        let app = [dir.path().join("app")];
        let mut before = Loaded::read(&own, &app).unwrap();
        let mut changed = || {
            let now = Loaded::read(&own, &app).unwrap();
            let changed = now.since(&before);
            before = now;
            changed
        };
        let tally = || vec![Source::Package("local/tally".to_owned())];
        let mine = |name: &str| vec![Source::Own(name.to_owned())];
        assert_eq!(changed(), []);

        write(plugin.join("target/run"), "a program");
        assert_eq!(changed(), tally());
        write(plugin.join("providers/wasm/target/out"), "x");
        assert_eq!(changed(), tally());
        write(plugin.join("providers/wasm/Cargo.lock"), "x");
        assert_eq!(changed(), tally());
        write(own.join("mods/window-3/main.luau"), "x");
        assert_eq!(changed(), []);

        write(own.join("providers/mine/provider.toml"), "x");
        assert_eq!(changed(), mine("providers/mine"));
        write(own.join("mods/settings-chats/main.luau"), "x");
        assert_eq!(changed(), mine("mods/settings-chats"));
        write(own.join(CAPABILITIES_FILE), "x");
        assert_eq!(changed(), mine(CAPABILITIES_FILE));
        write(app[0].join("providers/chat/provider.toml"), "x");
        let chat = Source::App("providers/chat".to_owned());
        assert_eq!(changed(), [chat]);
    }

    #[cfg(unix)]
    #[test]
    fn what_a_link_leads_to_counts_and_a_loop_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (plugin, beside) = (dir.path().join("tally"), dir.path().join("beside"));
        fs::create_dir_all(&plugin).unwrap();
        fs::create_dir_all(&beside).unwrap();
        std::os::unix::fs::symlink(&beside, plugin.join("providers")).unwrap();
        std::os::unix::fs::symlink(&plugin, plugin.join("again")).unwrap();
        let before = print(&plugin).unwrap();
        assert_eq!(print(&plugin).unwrap(), before);
        fs::write(beside.join("run"), "x").unwrap();
        assert_ne!(print(&plugin).unwrap(), before);
    }

    #[test]
    fn turning_one_on_covers_what_it_brings_and_nothing_else() {
        let loaded = |of: &[(Source, u8)]| {
            Loaded((of.iter().cloned()).map(|(of, n)| (of, [n; 32])).collect())
        };
        let package = |id: &str| Source::Package(id.to_owned());
        let before = loaded(&[(package("a"), 0), (package("b"), 0)]);
        let brought = [(package("a"), 1), (package("b"), 0), (package("c"), 0)];
        assert!(loaded(&brought).only("a", &before));
        assert!(!loaded(&[(package("a"), 1), (package("b"), 1)]).only("a", &before));
        let own = (Source::Own("providers/x".to_owned()), 0);
        assert!(!loaded(&[(package("a"), 1), own]).only("a", &before));
    }
}
