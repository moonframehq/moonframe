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
}

/// The files of each [`Source`], as digests. Reading them blocks: call it
/// off the main thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded(BTreeMap<Source, Print>);

impl Loaded {
    /// What is in `own` now. Chats' windows are left out: agents write them,
    /// and they load as they are saved.
    pub fn read(own: &Path) -> Result<Self, String> {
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
/// git's, and what building a wasm provider leaves.
pub(super) fn print(path: &Path) -> Result<Print, String> {
    let mut hasher = Sha256::new();
    add(path, &mut hasher, true).map_err(|error| said(path, &error))?;
    Ok(hasher.finalize().into())
}

fn add(path: &Path, hasher: &mut Sha256, top: bool) -> io::Result<()> {
    // A package may be a link to its folder; one inside is only a name, and
    // what a file is read as.
    let kind = match top {
        true => fs::metadata(path),
        false => fs::symlink_metadata(path),
    };
    let kind = match kind {
        Ok(kind) => kind,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            hasher.update(b"gone");
            return Ok(());
        },
        Err(error) => return Err(error),
    };
    if kind.is_symlink() {
        part(
            hasher,
            b"link",
            fs::read_link(path)?.as_os_str().as_encoded_bytes(),
        );
    }
    if !kind.is_dir() {
        // A socket or a link to a folder has no bytes to read.
        if path.is_file() {
            part(hasher, b"file", &fs::read(path)?);
        }
        return Ok(());
    }
    let built = is_wasm(path);
    hasher.update(b"folder");
    for entry in entries(path)? {
        let Some(name) = entry.file_name() else {
            continue;
        };
        let skipped = name == ".git" || built && (name == "target" || name == "Cargo.lock");
        if !skipped {
            part(hasher, b"name", name.as_encoded_bytes());
            add(&entry, hasher, false)?;
        }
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
        let mut before = Loaded::read(&own).unwrap();
        let mut changed = || {
            let now = Loaded::read(&own).unwrap();
            let changed = now.since(&before);
            before = now;
            changed
        };
        let tally = || vec![Source::Package("local/tally".to_owned())];
        let mine = |name: &str| vec![Source::Own(name.to_owned())];
        assert_eq!(changed(), []);

        write(plugin.join("target/run"), "a program");
        assert_eq!(changed(), tally());
        // What a build leaves is not the plugin's.
        write(plugin.join("providers/wasm/target/out"), "x");
        assert_eq!(changed(), []);
        write(own.join("mods/window-3/main.luau"), "x");
        assert_eq!(changed(), []);

        write(own.join("providers/mine/provider.toml"), "x");
        assert_eq!(changed(), mine("providers/mine"));
        write(own.join("mods/settings-chats/main.luau"), "x");
        assert_eq!(changed(), mine("mods/settings-chats"));
        write(own.join(CAPABILITIES_FILE), "x");
        assert_eq!(changed(), mine(CAPABILITIES_FILE));
    }
}
