//! What the app loaded, to tell which code has changed since: loading one
//! plugin again reads them all, so whoever asks for that must say so.

use {
    super::super::{DIR, List, replaced::REPLACES_FILE},
    moonframe_providers::CAPABILITIES_FILE,
    sha2::{Digest as _, Sha256},
    std::{
        collections::BTreeMap,
        fs,
        io::{self, Read as _},
        path::{Path, PathBuf},
        time::UNIX_EPOCH,
    },
};

/// Most files and folders read of one [`Source`], and most bytes.
const MAX_ENTRIES: usize = 50_000;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// What a file or folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Print {
    digest: [u8; 32],
    /// All of it was read; else it always counts as changed.
    sure: bool,
}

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
                let mut print = print(&folder.join(&name))?;
                let source = Source::App(name);
                // More than one may bring it.
                if let Some(under) = found.get(&source) {
                    let both = [under.digest, print.digest].concat();
                    print.digest = Sha256::digest(both).into();
                    print.sure &= under.sure;
                }
                found.insert(source, print);
            }
        }
        Ok(Self(found))
    }

    /// What is new or different here since `before`, or may be.
    pub fn since(&self, before: &Self) -> Vec<Source> {
        let changed =
            (self.0.iter()).filter(|(of, now)| !now.sure || before.0.get(of) != Some(now));
        changed.map(|(of, _)| of.clone()).collect()
    }

    /// What could not be read whole, by name: nobody can tell whether it
    /// changed.
    pub fn unread(&self) -> Vec<&str> {
        let unread = self.0.iter().filter(|(_, print)| !print.sure);
        let names = unread.map(|(of, _)| match of {
            Source::Package(name) | Source::Own(name) | Source::App(name) => name.as_str(),
        });
        names.collect()
    }

    /// Takes in what the user turned on or off themselves, from what is there
    /// `now`. An edit to any other stays one: not every such change loads it.
    pub fn switched(&mut self, now: &Self) {
        let taken = |of: &Source| match of {
            Source::Package(_) => true,
            // Read whenever the packages are.
            Source::Own(name) => is_rules(name),
            Source::App(_) => false,
        };
        self.0.retain(|of, _| !taken(of) || now.0.contains_key(of));
        for (of, print) in now.0.iter().filter(|(of, _)| taken(of)) {
            let kept = self.0.entry(of.clone()).or_insert(*print);
            if matches!(of, Source::Own(_)) {
                *kept = *print;
            }
        }
    }

    /// Whether turning `id` on or off since `before` is all that changed: it
    /// may bring packages it needs, and what the user allows is kept.
    pub fn only(&self, id: &str, before: &Self) -> bool {
        let mut changed = (self.0.iter()).filter(|(of, now)| before.0.get(of) != Some(now));
        changed.all(|(source, _)| match source {
            Source::Package(other) => other == id || !before.0.contains_key(source),
            Source::Own(name) => is_rules(name),
            Source::App(_) => false,
        })
    }
}

/// Whether the user's file `name` says what packages may do.
fn is_rules(name: &str) -> bool {
    [CAPABILITIES_FILE, REPLACES_FILE].contains(&name)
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

/// The file or folder at `path`: every name and byte in it, but
/// for git's and a wasm provider's builds, told by size and time. Links
/// are not followed: what one leads to inside is read where it is, and one
/// that leads outside makes the print unsure.
pub(super) fn print(path: &Path) -> Result<Print, String> {
    print_at(path, MAX_ENTRIES, MAX_BYTES).map_err(|error| said(path, &error))
}

fn print_at(path: &Path, entries: usize, bytes: u64) -> io::Result<Print> {
    let mut walk = Walk {
        top: path.to_owned(),
        root: path.canonicalize().unwrap_or_else(|_| path.to_owned()),
        hasher: Sha256::new(),
        sure: true,
        entries,
        bytes,
    };
    walk.add(path)?;
    Ok(Print {
        digest: walk.hasher.finalize().into(),
        sure: walk.sure,
    })
}

struct Walk {
    /// The source, as it is named.
    top: PathBuf,
    /// The same, as it really is.
    root: PathBuf,
    hasher: Sha256,
    sure: bool,
    /// How many more names and bytes are read.
    entries: usize,
    bytes: u64,
}

impl Walk {
    fn add(&mut self, path: &Path) -> io::Result<()> {
        if self.entries == 0 || self.bytes == 0 {
            self.sure = false;
            return Ok(());
        }
        self.entries -= 1;
        let kind = match fs::symlink_metadata(path) {
            Ok(kind) => kind,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.hasher.update(b"gone");
                return Ok(());
            },
            Err(error) => return Err(error),
        };
        if kind.is_symlink() {
            let to = fs::read_link(path)?;
            part(&mut self.hasher, b"link", to.as_os_str().as_encoded_bytes());
            self.sure &= self.reads(path);
            return Ok(());
        }
        if kind.is_file() {
            self.sure &= kind.len() <= self.bytes;
            let mut bytes = Vec::new();
            (fs::File::open(path)?.take(self.bytes)).read_to_end(&mut bytes)?;
            self.bytes -= bytes.len() as u64;
            part(&mut self.hasher, b"file", &bytes);
            return Ok(());
        }
        // A socket has no bytes to read.
        if !kind.is_dir() {
            return Ok(());
        }
        let builds = is_wasm(path);
        self.hasher.update(b"folder");
        for entry in entries(path)? {
            let Some(name) = entry.file_name() else {
                continue;
            };
            part(&mut self.hasher, b"name", name.as_encoded_bytes());
            // Large, and nothing the app runs of itself. The app builds
            // elsewhere: a build in here is its author's.
            if name == ".git" || builds && name == "target" {
                self.stamp(&entry)?;
                continue;
            }
            self.add(&entry)?;
        }
        self.hasher.update(b"end");
        Ok(())
    }

    /// Whether what the link at `path` leads to is read for itself: never
    /// that of a source that is a link, as nothing else of it is read.
    fn reads(&self, path: &Path) -> bool {
        if path == self.top {
            return false;
        }
        let Ok(to) = path.canonicalize() else {
            return false;
        };
        (to.strip_prefix(&self.root)).is_ok_and(|inside| {
            let unread = |name: &std::ffi::OsStr| name == ".git" || name == "target";
            !inside.iter().any(unread)
        })
    }

    /// Adds what is in `path` by name, size and time.
    fn stamp(&mut self, path: &Path) -> io::Result<()> {
        if self.entries == 0 {
            self.sure = false;
            return Ok(());
        }
        self.entries -= 1;
        let kind = fs::symlink_metadata(path)?;
        self.sure &= !kind.is_symlink();
        part(&mut self.hasher, b"size", &kind.len().to_le_bytes());
        let since = (kind.modified()?.duration_since(UNIX_EPOCH)).unwrap_or_default();
        part(&mut self.hasher, b"time", &since.as_nanos().to_le_bytes());
        if !kind.is_dir() {
            return Ok(());
        }
        for entry in entries(path)? {
            let name = entry.file_name().unwrap_or_default();
            part(&mut self.hasher, b"name", name.as_encoded_bytes());
            self.stamp(&entry)?;
        }
        self.hasher.update(b"end");
        Ok(())
    }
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

    fn loaded(of: &[(Source, u8)]) -> Loaded {
        let print = |digest: u8| Print {
            digest: [digest; 32],
            sure: true,
        };
        Loaded((of.iter().cloned()).map(|(of, n)| (of, print(n))).collect())
    }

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
        // A provider's command can be anywhere in it.
        write(plugin.join(".git/run"), "a program");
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
    fn a_link_is_not_followed_and_one_that_leaves_always_counts() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let plugin = dir.path().join("tally");
        fs::create_dir_all(plugin.join("mods")).unwrap();
        fs::write(plugin.join("mods/a"), "x").unwrap();
        symlink(&plugin, plugin.join("again")).unwrap();
        symlink("mods/a", plugin.join("b")).unwrap();
        assert!(print(&plugin).unwrap().sure);

        symlink("/", plugin.join("all")).unwrap();
        let now = print(&plugin).unwrap();
        assert!(!now.sure);
        assert_eq!(print(&plugin).unwrap(), now);
        let loaded = Loaded([(Source::Package("a".to_owned()), now)].into());
        assert_eq!(loaded.since(&loaded).len(), 1);
        assert!(loaded.only("b", &loaded));
        assert_eq!(loaded.unread(), ["a"]);

        // One that is itself a link shows nothing of what it holds.
        let own = dir.path().join("own");
        fs::create_dir_all(own.join("providers")).unwrap();
        assert!(Loaded::read(&own, &[]).unwrap().unread().is_empty());
        symlink(plugin.join("mods"), own.join("providers/runner")).unwrap();
        let loaded = Loaded::read(&own, &[]).unwrap();
        assert_eq!(loaded.unread(), ["providers/runner"]);
    }

    #[test]
    fn a_folder_too_large_to_read_is_never_taken_as_known() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            fs::write(dir.path().join(name), "xxxx").unwrap();
        }
        assert!(print_at(dir.path(), 4, 13).unwrap().sure);
        assert!(!print_at(dir.path(), 3, 13).unwrap().sure);
        assert!(!print_at(dir.path(), 4, 8).unwrap().sure);
        assert!(!print_at(dir.path(), 4, 10).unwrap().sure);
    }

    #[test]
    fn the_users_own_switch_leaves_pending_edits_pending() {
        let package = |id: &str| Source::Package(id.to_owned());
        let own = || Source::Own("providers/x".to_owned());
        let rules = || Source::Own(CAPABILITIES_FILE.to_owned());
        let mut before = loaded(&[(package("a"), 0), (package("b"), 0), (rules(), 0)]);
        // The user turned `c` on and `b` off; an agent changed `a` and planted
        // a provider.
        let now = loaded(&[
            (package("a"), 1),
            (package("c"), 0),
            (own(), 0),
            (rules(), 1),
        ]);
        before.switched(&now);
        assert_eq!(now.since(&before), [package("a"), own()]);
        assert!(!before.0.contains_key(&package("b")));
    }

    #[test]
    fn turning_one_on_covers_what_it_brings_and_nothing_else() {
        let package = |id: &str| Source::Package(id.to_owned());
        let before = loaded(&[(package("a"), 0), (package("b"), 0)]);
        let brought = [(package("a"), 1), (package("b"), 0), (package("c"), 0)];
        assert!(loaded(&brought).only("a", &before));
        assert!(!loaded(&[(package("a"), 1), (package("b"), 1)]).only("a", &before));
        let own = (Source::Own("providers/x".to_owned()), 0);
        assert!(!loaded(&[(package("a"), 1), own]).only("a", &before));
    }
}
