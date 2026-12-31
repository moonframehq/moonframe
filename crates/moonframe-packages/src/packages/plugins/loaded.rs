//! What the app loaded, to tell which code has changed since: loading one
//! plugin again reads them all, so whoever asks for that must say so.

use {
    super::{
        super::{DIR, List, replaced::REPLACES_FILE, unasked::UNASKED_FILE},
        rules::{self, Rules},
    },
    moonframe_providers::CAPABILITIES_FILE,
    sha2::{Digest as _, Sha256},
    std::{
        collections::BTreeMap,
        fs,
        io::{self, Read as _},
        iter,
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

/// What a file or folder holds, and when it was last touched: the same only
/// if nobody wrote there in between, not even to put it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub print: Print,
    touched: [u8; 32],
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
pub struct Loaded {
    found: BTreeMap<Source, Print>,
    /// Where each is.
    at: Vec<(Source, PathBuf)>,
    /// What each file in them holds, by where it really is.
    files: BTreeMap<PathBuf, [u8; 32]>,
    rules: Rules,
    /// When each was last touched, and which file it is: an edit undone
    /// again shows here alone.
    touched: [u8; 32],
}

impl Loaded {
    /// What is in `own` and the app's own folders, `shipped`, now. Chats' windows are left out: agents write them,
    /// and they load as they are saved.
    pub fn read(own: &Path, shipped: &[PathBuf]) -> Result<Self, String> {
        let mut found = BTreeMap::new();
        let mut at = Vec::new();
        let mut files = BTreeMap::new();
        let mut touched = Sha256::new();
        let mut print = |path: &Path| {
            let read =
                print_at(path, MAX_ENTRIES, MAX_BYTES).map_err(|error| said(path, &error))?;
            touched.update(read.touched);
            files.extend(read.files);
            Ok::<_, String>(read.print)
        };
        // Those that hold what is read: one can be swapped whole.
        let mut around: Vec<PathBuf> = rules::FILES.iter().map(|file| own.join(file)).collect();
        for folder in iter::once(own).chain(shipped.iter().map(PathBuf::as_path)) {
            around.push(folder.to_owned());
            around.extend(FOLDERS.map(|name| folder.join(name)));
        }
        let list = List::read(own)?;
        for (id, entry) in &list.package {
            if entry.enabled {
                let folder = entry.folder(own, id);
                around.extend(folder.parent().map(Path::to_owned));
                let print = print(&folder)?;
                at.push((Source::Package(id.clone()), folder));
                found.insert(Source::Package(id.clone()), print);
            }
        }
        for (id, folder) in super::super::linked_requires::enabled_with_ids(&list, own) {
            around.extend(folder.parent().map(Path::to_owned));
            let print = print(&folder)?;
            at.push((Source::Package(id.clone()), folder));
            found.insert(Source::Package(id), print);
        }
        for name in own_code(own)? {
            let print = print(&own.join(&name))?;
            at.push((Source::Own(name.clone()), own.join(&name)));
            found.insert(Source::Own(name), print);
        }
        for folder in shipped {
            for name in own_code(folder)? {
                let mut print = print(&folder.join(&name))?;
                let path = folder.join(&name);
                let source = Source::App(name);
                at.push((source.clone(), path));
                // More than one may bring it.
                if let Some(under) = found.get(&source) {
                    let both = [under.digest, print.digest].concat();
                    print.digest = Sha256::digest(both).into();
                    print.sure &= under.sure;
                }
                found.insert(source, print);
            }
        }
        for path in around {
            // One that is not there is no less told by that.
            if let Ok(kind) = fs::symlink_metadata(&path) {
                stamp(&kind, &mut touched);
            }
            touched.update(b"next");
        }
        Ok(Self {
            found,
            at,
            files,
            rules: Rules::read(own)?,
            touched: touched.finalize().into(),
        })
    }

    /// What is new or different here since `before`, or may be.
    pub fn since(&self, before: &Self) -> Vec<Source> {
        let changed =
            (self.found.iter()).filter(|(of, now)| !now.sure || before.found.get(of) != Some(now));
        changed.map(|(of, _)| of.clone()).collect()
    }

    /// What was there `before` and no longer is: the app's own or a plugin's
    /// of the same name may load in its place.
    pub fn gone(&self, before: &Self) -> Vec<Source> {
        let gone = before
            .found
            .keys()
            .filter(|of| !self.found.contains_key(of));
        gone.cloned().collect()
    }

    /// What could not be read whole, by name: nobody can tell whether it
    /// changed.
    pub fn unread(&self) -> Vec<&str> {
        let unread = self.found.iter().filter(|(_, print)| !print.sure);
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
        self.found
            .retain(|of, _| !taken(of) || now.found.contains_key(of));
        for (of, print) in now.found.iter().filter(|(of, _)| taken(of)) {
            let kept = self.found.entry(of.clone()).or_insert(*print);
            if matches!(of, Source::Own(_)) {
                *kept = *print;
            }
        }
    }

    /// Whether the files are the same, whenever they were written.
    pub fn same(&self, other: &Self) -> bool {
        self.found == other.found && self.rules == other.rules
    }

    /// Whether turning `id`, whose files are in `folder` in `own`, on or off
    /// since `before` is all that changed, and it is `expected`.
    pub fn only(
        &self,
        id: &str,
        (own, folder): (&Path, &Path),
        expected: Option<Print>,
        before: &Self,
    ) -> bool {
        let place = moonframe_providers::place(own, folder);
        // Turned off, it is gone; these files may be with it.
        let covered = |source: &Source| match source {
            Source::Package(other) => other == id,
            Source::Own(name) => is_rules(name),
            Source::App(_) => false,
        };
        self.rules.only(id, &place, &before.rules)
            && self.gone(before).iter().all(covered)
            && self.found.iter().all(|(source, print)| match source {
                Source::Package(other) if other == id => expected == Some(*print),
                // Told apart by package above.
                Source::Own(name) if is_rules(name) => true,
                _ => before.found.get(source) == Some(print),
            })
    }

    /// Whether `bytes`, read from `path` to be loaded, are what it holds here;
    /// none, if nothing was there to read. Not told: words, looks and chats'
    /// windows, nor what is not read here and `loads_alone`, with no agent's
    /// asking.
    pub fn holds(&self, path: &Path, bytes: Option<&[u8]>, loads_alone: bool) -> bool {
        let real = path.canonicalize();
        let known = real.ok().and_then(|real| self.files.get(&real));
        if let Some(known) = known {
            return bytes.is_some_and(|bytes| <[u8; 32]>::from(Sha256::digest(bytes)) == *known);
        }
        if bytes.is_none() || loads_alone {
            return true;
        }
        let mut names = path.iter().rev().skip(1).map(|name| name.to_string_lossy());
        let (within, above) = (names.next(), names.next());
        let within = within.as_deref().unwrap_or_default();
        let words = path.extension().is_some_and(|kind| kind == "ftl");
        // `locales/<language>/<name>.ftl`, as the app looks for them.
        words && above.as_deref() == Some("locales")
            || above.is_some_and(|above| above == "mods") && is_chats(within)
            || path.ends_with("style.luau") && !FOLDERS.contains(&within)
    }

    /// The folders of `sources`.
    pub fn folders(&self, sources: &[Source]) -> Vec<PathBuf> {
        let at = self
            .at
            .iter()
            .filter(|(source, _)| sources.contains(source));
        at.map(|(_, path)| path.clone()).collect()
    }

    /// What the package `id` holds, if it is on.
    pub fn package(&self, id: &str) -> Option<Print> {
        self.found.get(&Source::Package(id.to_owned())).copied()
    }
}

/// The user's files that say what packages may do.
const RULES: &[&str] = &[CAPABILITIES_FILE, REPLACES_FILE, UNASKED_FILE];

/// Whether the user's file `name` is one of [`RULES`].
fn is_rules(name: &str) -> bool {
    RULES.contains(&name)
}

/// The folders of what the app loads.
const FOLDERS: [&str; 3] = ["components", "mods", "providers"];

/// What the user's folder holds that runs, or says what may.
fn own_code(own: &Path) -> Result<Vec<String>, String> {
    let files = ["main.luau", "style.luau"].iter().chain(RULES).copied();
    let mut names: Vec<String> = files
        .filter(|name| own.join(name).exists())
        .map(str::to_owned)
        .collect();
    debug_assert!(!names.iter().any(|name| name == DIR));
    for folder in FOLDERS {
        for entry in entries(&own.join(folder)).map_err(|error| said(&own.join(folder), &error))? {
            let Some(name) = entry.file_name().map(|name| name.to_string_lossy()) else {
                continue;
            };
            if folder != "mods" || !is_chats(&name) {
                names.push(format!("{folder}/{name}"));
            }
        }
    }
    Ok(names)
}

/// Whether the mod `name` is a chat's window.
fn is_chats(name: &str) -> bool {
    ["window-", "saved-"]
        .iter()
        .any(|kind| name.starts_with(kind))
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

/// The file or folder at `path`: every name and byte in it, git's and a
/// build's too, as a command can be anywhere. Links are not followed: what one
/// leads to inside is read where it is, and one that leads outside makes the
/// print unsure.
pub(super) fn print(path: &Path) -> Result<Print, String> {
    let read = print_at(path, MAX_ENTRIES, MAX_BYTES);
    read.map(|read| read.print)
        .map_err(|error| said(path, &error))
}

/// [`print`], and when it was last touched.
pub(super) fn stamped(path: &Path) -> Result<Stamp, String> {
    let read = print_at(path, MAX_ENTRIES, MAX_BYTES).map_err(|error| said(path, &error))?;
    Ok(Stamp {
        print: read.print,
        touched: read.touched,
    })
}

/// What reading one [`Source`] gave.
struct Read {
    print: Print,
    /// When what is in it was last touched.
    touched: [u8; 32],
    files: Vec<(PathBuf, [u8; 32])>,
}

fn print_at(path: &Path, entries: usize, bytes: u64) -> io::Result<Read> {
    let mut walk = Walk {
        top: path.to_owned(),
        root: path.canonicalize().unwrap_or_else(|_| path.to_owned()),
        hasher: Sha256::new(),
        touched: Sha256::new(),
        files: Vec::new(),
        sure: true,
        entries,
        bytes,
    };
    walk.add(path)?;
    let print = Print {
        digest: walk.hasher.finalize().into(),
        sure: walk.sure,
    };
    Ok(Read {
        print,
        touched: walk.touched.finalize().into(),
        files: walk.files,
    })
}

struct Walk {
    /// The source, as it is named.
    top: PathBuf,
    /// The same, as it really is.
    root: PathBuf,
    hasher: Sha256,
    touched: Sha256,
    files: Vec<(PathBuf, [u8; 32])>,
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
        stamp(&kind, &mut self.touched);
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
            let digest = Sha256::digest(&bytes);
            part(&mut self.hasher, b"file", &digest);
            // Joined with nothing, a path gets a slash at its end.
            let real = match path.strip_prefix(&self.top) {
                Ok(inside) if !inside.as_os_str().is_empty() => self.root.join(inside),
                _ => self.root.clone(),
            };
            self.files.push((real, digest.into()));
            return Ok(());
        }
        // What a pipe gives is known only once it is read.
        if !kind.is_dir() {
            self.sure = false;
            return Ok(());
        }
        self.hasher.update(b"folder");
        for entry in entries(path)? {
            let Some(name) = entry.file_name() else {
                continue;
            };
            part(&mut self.hasher, b"name", name.as_encoded_bytes());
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
        path.canonicalize()
            .is_ok_and(|to| to.starts_with(&self.root))
    }
}

/// Adds which file `kind` is of, and when it last changed: the system's own
/// time of that, where it keeps one, which no program can set back.
fn stamp(kind: &fs::Metadata, touched: &mut Sha256) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        touched.update(kind.dev().to_le_bytes());
        touched.update(kind.ino().to_le_bytes());
        touched.update(kind.ctime().to_le_bytes());
        touched.update(kind.ctime_nsec().to_le_bytes());
    }
    touched.update(kind.len().to_le_bytes());
    let written = kind.modified().ok();
    let since = written.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    touched.update(since.unwrap_or_default().as_nanos().to_le_bytes());
}

/// Adds `bytes` with their length, so no two trees read the same.
fn part(hasher: &mut Sha256, kind: &[u8], bytes: &[u8]) {
    hasher.update(kind);
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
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
        Loaded {
            found: (of.iter().cloned()).map(|(of, n)| (of, print(n))).collect(),
            ..Loaded::default()
        }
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
        let run = plugin.join(".git/run");
        write(run.clone(), "a program");
        assert_eq!(changed(), tally());
        // As long as before, and as old.
        let old = fs::metadata(&run).unwrap().modified().unwrap();
        write(run.clone(), "z program");
        let file = fs::File::options().write(true).open(&run).unwrap();
        file.set_modified(old).unwrap();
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
        write(own.join(CAPABILITIES_FILE), "x = 1");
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

        let socket = plugin.join("socket");
        let _held = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert!(!print(&plugin).unwrap().sure);
        fs::remove_file(&socket).unwrap();
        assert!(print(&plugin).unwrap().sure);

        symlink("/", plugin.join("all")).unwrap();
        let now = print(&plugin).unwrap();
        assert!(!now.sure);
        assert_eq!(print(&plugin).unwrap(), now);
        let loaded = Loaded {
            found: [(Source::Package("a".to_owned()), now)].into(),
            ..Loaded::default()
        };
        assert_eq!(loaded.since(&loaded).len(), 1);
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
    fn only_what_was_read_here_may_load() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str| {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "one").unwrap();
            path
        };
        let (main, mine) = (write("main.luau"), write("mods/a/main.luau"));
        let loaded = Loaded::read(dir.path(), &[]).unwrap();
        for path in [&main, &mine] {
            for alone in [false, true] {
                assert!(loaded.holds(path, Some(b"one"), alone));
                assert!(!loaded.holds(path, Some(b"two"), alone));
                assert!(!loaded.holds(path, None, alone));
            }
        }
        // One put there since, or in a package put there since.
        for name in [
            "components/style.luau",
            "packages/x/mods/b/main.luau",
            "locales/fr/main.luau",
            "locales/mods/b/main.luau",
        ] {
            let path = write(name);
            assert!(!loaded.holds(&path, Some(b"one"), false), "{name}");
            assert!(loaded.holds(&path, Some(b"one"), true), "{name}");
        }
        for name in [
            "style.luau",
            "locales/fr/app.ftl",
            "mods/window-1/main.luau",
        ] {
            assert!(loaded.holds(&write(name), Some(b"one"), false), "{name}");
        }
    }

    #[test]
    fn a_folder_too_large_to_read_is_never_taken_as_known() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            fs::write(dir.path().join(name), "xxxx").unwrap();
        }
        assert!(print_at(dir.path(), 4, 13).unwrap().print.sure);
        assert!(!print_at(dir.path(), 3, 13).unwrap().print.sure);
        assert!(!print_at(dir.path(), 4, 8).unwrap().print.sure);
        assert!(!print_at(dir.path(), 4, 10).unwrap().print.sure);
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
        assert!(!before.found.contains_key(&package("b")));
    }

    #[test]
    fn turning_one_on_covers_it_and_nothing_else() {
        let package = |id: &str| Source::Package(id.to_owned());
        let before = loaded(&[(package("b"), 0)]);
        let a = loaded(&[(package("a"), 1)]).package("a");
        let only = |of: &[(Source, u8)]| {
            let at = (Path::new("/own"), Path::new("/own/packages/a"));
            loaded(of).only("a", at, a, &before)
        };
        assert!(only(&[(package("a"), 1), (package("b"), 0)]));
        // Not as it was agreed to, another changed, and others put there.
        assert!(!only(&[(package("a"), 2), (package("b"), 0)]));
        assert!(!only(&[(package("a"), 1), (package("b"), 1)]));
        assert!(!only(&[(package("a"), 1), (package("c"), 0)]));
        let own = Source::Own("providers/x".to_owned());
        assert!(!only(&[(package("a"), 1), (own, 0)]));
    }

    #[test]
    fn what_is_deleted_is_a_change_too() {
        let package = |id: &str| Source::Package(id.to_owned());
        let own = || Source::Own("providers/x".to_owned());
        let app = || Source::App("providers/x".to_owned());
        let before = loaded(&[(package("a"), 0), (own(), 0), (app(), 0)]);
        let now = loaded(&[(package("a"), 0), (app(), 0)]);
        assert_eq!(now.since(&before), []);
        assert_eq!(now.gone(&before), [own()]);
        assert!(before.gone(&before).is_empty());

        let at = (Path::new("/own"), Path::new("/own/packages/a"));
        let a = before.package("a");
        assert!(before.only("a", at, a, &before));
        assert!(!now.only("a", at, a, &before));
        // Turned off, only it may go.
        assert!(loaded(&[(own(), 0), (app(), 0)]).only("a", at, a, &before));
        assert!(!loaded(&[(app(), 0)]).only("a", at, a, &before));
    }

    #[cfg(unix)]
    #[test]
    fn an_edit_undone_again_still_shows() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("mods/a/main.luau");
        fs::create_dir_all(main.parent().unwrap()).unwrap();
        fs::write(&main, "one").unwrap();
        let read = || Loaded::read(dir.path(), &[]).unwrap();
        let before = read();
        assert_eq!(read(), before);
        let old = fs::metadata(&main).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&main, "two").unwrap();
        fs::write(&main, "one").unwrap();
        let file = fs::File::options().write(true).open(&main).unwrap();
        file.set_modified(old).unwrap();
        let now = read();
        assert!(now.same(&before) && now != before);
    }
}
