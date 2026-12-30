//! The `folders` provider: folders to look through, each for the one mod
//! instance that asked and in the window it asked from. `fs` is Cabinet's:
//! one folder for a whole window, published to every mod, with moving and
//! trashing. Here an agent may have written the window itself. What
//! is on the user's disk goes only to the mod that shows it to them.
//!
//! - `{ look = "<path>" }` opens a folder, or the folder of a file. The mod
//!   hears `{ folder = <as `app.fs`>, root, file? }`, then and as anything in
//!   it changes, or `{ missing = "<path>" }`.
//! - While one is open it takes what `fs` does to look around (`LOOKS`):
//!   `open_dir`, `watch`, `preview`, `thumbs`, `show_hidden`, and `open`,
//!   which opens a document in its default app. Never pass a write on to `fs`.
//! - On Linux and macOS, `prepare` reviews a single new folder or rename in
//!   the current listing, or the last rename in reverse. Only `confirm` with
//!   that review's one-use ticket can change anything (see `changes`).
//! - `{ reveal = "<path>" }` shows it in the system's file browser, and never
//!   opens it. `open` does the same for all but the kinds of file known to be
//!   read (`READ`), wherever a link or an alias leads. Who wrote the window
//!   chose the path, so a click on it must not start a program.
//! - `{ find = "<path>", by? }` says which row of its folder a file is, as
//!   `{ found = "<path>", index = <row, or false>, by? }`: lists can be too
//!   long for a mod to look through in the time of a frame.
//! - `{ folder = false }` says this one was closed for others, opened since:
//!   `look` opens it again.
//!
//! `[settings] readers` names the mods that may ask. Such a mod should be
//! `guarded` and offer agents nothing, so whoever places it learns nothing.
//! `app.folders = { available = true }`, and no more.

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "folders/changes.rs"]
mod changes;

use {
    crate::{Data, Handle, Native, natives::file_session},
    moonframe_providers::{Event, Mods, Origin},
    std::{
        path::{Path, PathBuf},
        process::Command,
        sync::{Arc, Mutex, PoisonError},
    },
};

/// Open at once, the last used first: nobody says when a mod is gone.
const MOST: usize = 8;

/// What a mod may ask of the folder it has open.
const LOOKS: &[&str] = &[
    // keep-sorted start
    "clear_error",
    "descending",
    "filter",
    "open",
    "open_dir",
    "preview",
    "refresh",
    "show_hidden",
    "sort",
    "stepping",
    "thumbs",
    "watch",
    // keep-sorted end
];

/// Files that are read, looked at or played, by how their names end. Any other
/// is shown in its folder: the kinds that start something have no end.
const READ: &[&str] = &[
    // keep-sorted start
    "aac", "avif", "bmp", "c", "cpp", "css", "csv", "doc", "docx", "epub", "flac", "gif", "go", "h",
    "heic", "htm", "html", "ics", "jpeg", "jpg", "json", "key", "log", "luau", "m4a", "m4v",
    "markdown", "md", "mkv", "mov", "mp3", "mp4", "numbers", "odp", "ods", "odt", "ogg", "opus",
    "pages", "pdf", "png", "ppt", "pptx", "rs", "rtf", "svg", "swift", "tif", "tiff", "toml",
    "tsv", "txt", "wav", "webm", "webp", "xls", "xlsx", "xml", "yaml",
    "yml",
    // keep-sorted end
];

struct Session {
    origin: Origin,
    from: String,
    fs: Box<dyn Native>,
    host: Handle,
    /// The folders last told of, by path, as in `app.fs.directories`.
    listed: Arc<Mutex<Listing>>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    changes: Option<changes::Changes>,
}

#[derive(Clone, Default)]
struct Listing {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    path: String,
    directories: Data,
}

#[derive(Default)]
pub(super) struct Folders {
    readers: Mods,
    /// The last used first.
    open: Vec<Session>,
}

impl Native for Folders {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.readers = Mods::from_settings(host.settings(), "readers");
        host.publish(Data::map([("available", true.into())]));
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let origin = host.origin();
        if from.is_empty() {
            if message.get("closed").and_then(Data::as_bool) == Some(true) {
                self.open.retain(|session| session.origin != origin);
            }
            return;
        }
        // An instance of the mod itself, never one drawn inside another.
        let name = from.split('#').next().unwrap_or(from);
        if from.contains('/') || !self.readers.allows(name) {
            return;
        }
        let at =
            (self.open.iter()).position(|session| session.origin == origin && session.from == from);
        if let Some(asked) = message.get("look").and_then(Data::as_str) {
            if let Some(at) = at {
                self.open.remove(at);
            }
            self.look(host, from, asked);
        } else if let Some(at) = at {
            let session = self.open.remove(at);
            self.open.insert(0, session);
            let Some(session) = self.open.first_mut() else {
                return;
            };
            if let Some(path) = message.get("find").and_then(Data::as_str) {
                let dirs = session
                    .listed
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .directories
                    .clone();
                let index = row_of(&dirs, path);
                let index = index.map_or(Data::from(false), Data::from);
                let by = message.get("by").cloned().unwrap_or(Data::Nil);
                let told = [("found", path.into()), ("index", index), ("by", by)];
                host.send(from, Data::map(told));
                return;
            }
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            if session.change(host, &message) {
                return;
            }
            let (looks, revealed) = looks_only(message);
            session.fs.receive(&session.host, from, looks);
            if let Some(path) = revealed {
                // Its own thread, as it waits for the command to end.
                std::thread::spawn(move || reveal(&path));
            }
        } else {
            host.send(from, Data::map([("folder", false.into())]));
        }
    }
}

impl Folders {
    fn look(&mut self, host: &Handle, from: &str, asked: &str) {
        let Some((root, file)) = place(asked) else {
            host.send(from, Data::map([("missing", asked.into())]));
            return;
        };
        let origin = host.origin();
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        // Adding another reader must never give it write access. Only
        // mounted instances of the guarded browser have review controls.
        let changes = from
            .strip_prefix("folder-browser#")
            .filter(|id| !id.is_empty())
            .and_then(|_| changes::Changes::new(&root));
        let root = Data::from(root.to_string_lossy().into_owned());
        let file = file.map_or(Data::Nil, |file| file.to_string_lossy().into_owned().into());
        let settings = Data::map([
            ("start", root.clone()),
            ("writers", Data::List(vec![from.into()])),
        ]);
        let (to, sender) = (from.to_owned(), host.clone());
        let listed = Arc::new(Mutex::new(Listing::default()));
        let last = Arc::clone(&listed);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let editable = changes.is_some();
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let editable = false;
        let local = Handle::new(
            host.name(),
            host.dir(),
            settings,
            Arc::new(move |event| {
                if let Event::Published { data, .. } = event {
                    *last.lock().unwrap_or_else(PoisonError::into_inner) = Listing {
                        #[cfg(any(target_os = "linux", target_os = "macos"))]
                        path: data
                            .get("path")
                            .and_then(Data::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        directories: data.get("directories").cloned().unwrap_or(Data::Nil),
                    };
                    let told = [
                        ("editable", editable.into()),
                        ("folder", data),
                        ("root", root.clone()),
                        ("file", file.clone()),
                    ];
                    sender.send_to_origin(origin, &to, Data::map(told));
                }
            }),
        );
        let mut fs = file_session(moonframe_fs::ClipboardMoves::default());
        if let Err(error) = fs.start(&local) {
            tracing::warn!("cannot show a folder: {error}");
            host.send(from, Data::map([("missing", asked.into())]));
            return;
        }
        self.open.insert(0, Session {
            origin,
            from: from.to_owned(),
            fs,
            host: local,
            listed,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            changes,
        });
        for closed in self.open.drain(MOST.min(self.open.len())..) {
            let told = Data::map([("folder", false.into())]);
            host.send_to_origin(closed.origin, &closed.from, told);
        }
    }
}

/// The row of `path`, from 1, in its folder's list.
fn row_of(directories: &Data, path: &str) -> Option<i64> {
    let over = Path::new(path).parent()?.to_str()?;
    let Some(Data::VirtualList(rows)) = directories.get(over)?.get("entries") else {
        return None;
    };
    let at = (0..rows.len())
        .find(|row| (rows.field(*row, "path")).is_some_and(|at| at.as_str() == Some(path)))?;
    i64::try_from(at + 1).ok()
}

/// The folder to open for `asked`, and the file in it when it is one. An app
/// is a file here, as in the Finder, though it is a folder on disk.
fn place(asked: &str) -> Option<(PathBuf, Option<PathBuf>)> {
    let asked = asked.trim();
    let path = match asked.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
            Path::new(&home).join(rest.trim_start_matches('/'))
        },
        _ => PathBuf::from(asked),
    };
    // Without `.`, `..` kept apart from links, and no slash at the end.
    let path: PathBuf = path.components().collect();
    if !path.is_absolute() {
        return None;
    }
    if path.is_dir() && !package(&path) {
        return Some((path, None));
    }
    path.exists()
        .then(|| Some((path.parent()?.to_owned(), Some(path.clone()))))?
}

#[cfg(all(feature = "fs", target_os = "macos"))]
fn package(path: &Path) -> bool {
    (super::file_services::SERVICES.package)(path)
}

#[cfg(not(all(feature = "fs", target_os = "macos")))]
fn package(_: &Path) -> bool {
    false
}

#[cfg(all(feature = "fs", target_os = "macos"))]
fn resolve(path: &Path) -> Option<PathBuf> {
    let target = (super::file_services::SERVICES.resolve)(path).ok()?;
    target.canonicalize().ok()
}

#[cfg(not(all(feature = "fs", target_os = "macos")))]
fn resolve(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok()
}

/// What of `message` only looks around, and what to show in the system's file
/// browser: what was asked to be, or to be opened when that could run it.
fn looks_only(message: Data) -> (Data, Option<PathBuf>) {
    let Data::Map(mut fields) = message else {
        return (Data::Nil, None);
    };
    let path = |value: Data| {
        let path = PathBuf::from(value.as_str()?);
        path.is_absolute().then_some(path)
    };
    let mut revealed = fields.remove("reveal").and_then(path);
    if let Some(asked) = fields.remove("open").and_then(path) {
        // What is opened is the very path that was checked.
        if let Some(file) = readable(&asked) {
            fields.insert("open".into(), file.into());
        } else {
            revealed = revealed.or(Some(asked));
        }
    }
    fields.retain(|key, _| LOOKS.contains(&key.as_str()));
    (Data::Map(fields), revealed)
}

/// Where `path` leads, when that is a file opening which only reads it. No
/// when in doubt.
fn readable(path: &Path) -> Option<String> {
    let file = resolve(path)?;
    let meta = file.metadata().ok()?;
    let end = file.extension()?.to_str()?.to_ascii_lowercase();
    #[cfg(unix)]
    let executable = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let executable = false;
    if !meta.is_file() || executable || !READ.contains(&end.as_str()) {
        return None;
    }
    let file = file.to_str()?;
    // The file engine trims a path, which would then name another file.
    let plain = !cfg!(windows) || plain(file);
    (file.trim() == file && plain).then(|| file.to_owned())
}

/// Whether `cmd`, which opens files on Windows, reads all of `path` as one
/// name: letters, digits and the few signs it gives no meaning. (Spaces are
/// quoted on the way there.)
fn plain(path: &str) -> bool {
    path.chars()
        .all(|c| c.is_alphanumeric() || r"\/:?._- ".contains(c))
}

/// The folder that shows `path`: itself, or the one it is in. Never a file,
/// which a file browser given it would open.
fn folder_of(path: &Path) -> Option<&Path> {
    if path.is_dir() {
        return Some(path);
    }
    path.parent().filter(|over| path.exists() && over.is_dir())
}

/// Shows `path` in the system's file browser, without opening it.
pub(super) fn reveal(path: &Path) {
    let Some(folder) = folder_of(path) else {
        return;
    };
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("/usr/bin/open");
        command.arg("-R").arg(path);
        command
    } else {
        let mut command = Command::new(if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        });
        command.arg(folder);
        command
    };
    if let Err(error) = command.status() {
        tracing::warn!("cannot show {}: {error}", path.display());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{
            fs, thread,
            time::{Duration, Instant},
        },
    };

    const MOD: &str = "folder-browser#a";

    type Told = Arc<Mutex<Vec<(String, Data)>>>;

    /// The provider, and what it told whom. Nothing it finds may be published.
    fn provider() -> (Folders, Handle, Told) {
        let told = Told::default();
        let heard = Arc::clone(&told);
        let host = Handle::new(
            "folders",
            Path::new("."),
            Data::map([("readers", Data::List(vec!["folder-browser".into()]))]),
            Arc::new(move |event| match event {
                Event::Sent { to, msg, .. } => heard.lock().unwrap().push((to, msg)),
                Event::Published { data, .. } => {
                    assert_eq!(data, Data::map([("available", true.into())]));
                },
                _ => {},
            }),
        );
        let mut folders = Folders::default();
        folders.start(&host).unwrap();
        (folders, host, told)
    }

    fn until(told: &Told, what: &str, done: impl Fn(&str, &Data) -> bool) -> Data {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if let Some((_, msg)) = (told.lock().unwrap().iter()).find(|(to, msg)| done(to, msg)) {
                return msg.clone();
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("never {what}: {:?}", told.lock().unwrap());
    }

    fn listed(msg: &Data, path: &Path) -> Vec<String> {
        let dirs = msg.get("folder").and_then(|fs| fs.get("directories"));
        match dirs.and_then(|dirs| dirs.get(path.to_str()?)?.get("entries")) {
            Some(Data::VirtualList(rows)) => (0..rows.len())
                .filter_map(|row| Some(rows.field(row, "name")?.as_str()?.to_owned()))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn ask(key: &str, value: &Path) -> Data {
        Data::map([(key, value.to_str().unwrap().into())])
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    mod edits {
        include!("folders/tests.rs");
    }

    #[test]
    fn a_folder_goes_to_the_one_who_asked_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let trip = dir.path().join("trip");
        fs::create_dir(&trip).unwrap();
        fs::write(trip.join("budget.csv"), "a,b").unwrap();
        let (mut folders, host, told) = provider();
        folders.receive(&host, MOD, ask("look", &trip));
        until(&told, "listed", |to, msg| {
            to == MOD && listed(msg, &trip) == ["budget.csv"]
        });

        // It hears of a new file by itself.
        fs::write(trip.join("notes.md"), "").unwrap();
        until(&told, "told of the new file", |_, msg| {
            listed(msg, &trip).len() == 2
        });

        let file = trip.join("budget.csv");
        let trash = Data::List(vec![file.to_str().unwrap().into()]);
        let mut both = Data::map([("trash", trash), ("show_hidden", true.into())]);
        if let Data::Map(fields) = &mut both {
            fields.insert("mkdir".into(), Data::map([("name", "new".into())]));
        }
        folders.receive(&host, MOD, both);
        until(&told, "shown hidden files", |_, msg| {
            let fs = msg.get("folder").unwrap();
            fs.get("show_hidden") == Some(&true.into())
        });
        assert!(file.exists() && !trip.join("new").exists());
    }

    #[test]
    fn a_file_opens_its_folder_and_a_missing_one_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("budget.csv");
        fs::write(&file, "").unwrap();
        let (mut folders, host, told) = provider();
        folders.receive(&host, MOD, ask("look", &file));
        let msg = until(&told, "opened", |_, msg| msg.get("folder").is_some());
        assert_eq!(msg.get("root"), ask("look", dir.path()).get("look"));
        assert_eq!(msg.get("file"), ask("look", &file).get("look"));
        folders.receive(&host, MOD, ask("look", &dir.path().join("gone")));
        until(&told, "missing", |_, msg| msg.get("missing").is_some());
        assert_eq!(place("Downloads"), None);
        assert!(place("~/").is_some_and(|(home, file)| home.is_dir() && file.is_none()));
    }

    #[test]
    fn a_file_is_found_however_long_the_list() {
        let dir = tempfile::tempdir().unwrap();
        for at in 0..4_500 {
            fs::write(dir.path().join(format!("{at:04}.txt")), "").unwrap();
        }
        let (mut folders, host, told) = provider();
        folders.receive(&host, MOD, ask("look", dir.path()));
        let msg = until(&told, "listed", |_, msg| {
            listed(msg, dir.path()).len() == 4_500
        });
        let last = dir.path().join("4499.txt");
        let row = (listed(&msg, dir.path()).iter()).position(|name| name == "4499.txt");
        folders.receive(&host, MOD, ask("find", &last));
        let found = until(&told, "found", |_, msg| msg.get("found").is_some());
        let row = i64::try_from(row.unwrap() + 1).unwrap();
        assert_eq!(found.get("index"), Some(&row.into()));

        told.lock().unwrap().clear();
        folders.receive(&host, MOD, ask("find", &dir.path().join("gone.txt")));
        let found = until(&told, "answered", |_, msg| msg.get("found").is_some());
        assert_eq!(found.get("index"), Some(&false.into()));
    }

    #[test]
    fn what_could_run_is_shown_and_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        // As links in it lead: macOS keeps temporary files behind one.
        let dir = dir.path().canonicalize().unwrap();
        let nothing = Data::Map(Default::default());
        let file = |name: &str| {
            let path = dir.join(name);
            fs::write(&path, "").unwrap();
            path
        };
        let shown = |path: PathBuf| {
            for key in ["open", "reveal"] {
                let asked = looks_only(ask(key, &path));
                assert_eq!(asked, (nothing.clone(), Some(path.clone())));
            }
        };

        let budget = file("budget.CSV");
        let opened = ask("open", &budget);
        assert_eq!(looks_only(opened.clone()), (opened.clone(), None));
        let app = dir.join("Trip.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        shown(app.clone());
        for name in [
            "a.terminal",
            "a.command",
            "a.jar",
            "a.inetloc",
            "a.lnk",
            "README",
        ] {
            shown(file(name));
        }
        shown(dir.join("gone.txt"));
        assert!(plain(r"\\?\C:\Été 2026\trip_1-a.txt"));
        for sign in "&|<>^%!\"(),;=\u{a0}\n".chars() {
            assert!(!plain(&format!(r"C:\a{sign}b.txt")), "{sign:?}");
        }
        // Only a folder is ever given to the file browser.
        assert_eq!(folder_of(&budget), Some(dir.as_path()));
        assert_eq!(folder_of(&dir), Some(dir.as_path()));
        assert_eq!(folder_of(&dir.join("gone.txt")), None);
        assert_eq!(folder_of(&dir.join("a.jar/gone")), None);
        // Trimmed by the file engine, this would be the app.
        shown(dir.join("Trip.app "));
        for path in ["~/budget.csv", "budget.csv"] {
            let asked = looks_only(ask("open", Path::new(path)));
            assert_eq!(asked, (nothing.clone(), None));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let script = file("script.txt");
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
            shown(script);
            // A link is what it leads to, whatever its name says.
            symlink(&app, dir.join("app.txt")).unwrap();
            shown(dir.join("app.txt"));
            symlink(&budget, dir.join("link")).unwrap();
            assert_eq!(looks_only(ask("open", &dir.join("link"))), (opened, None));
        }
        // An app is picked in its folder, not looked into.
        #[cfg(target_os = "macos")]
        assert_eq!(place(app.to_str().unwrap()), Some((dir.clone(), Some(app))));
    }

    #[test]
    fn only_its_own_mod_may_look() {
        let dir = tempfile::tempdir().unwrap();
        let (mut folders, host, told) = provider();
        for other in ["window-7#shown", "shell", "window-7/folder-browser#a"] {
            folders.receive(&host, other, ask("look", dir.path()));
        }
        assert!(folders.open.is_empty() && told.lock().unwrap().is_empty());
    }

    #[test]
    fn the_one_used_longest_ago_makes_room_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let (mut folders, host, told) = provider();
        let name = |at: usize| format!("folder-browser#{at}");
        for at in 0..MOST {
            folders.receive(&host, &name(at), ask("look", dir.path()));
        }
        // The first is used again, so the second goes.
        folders.receive(&host, &name(0), Data::map([("refresh", true.into())]));
        folders.receive(&host, &name(MOST), ask("look", dir.path()));
        assert_eq!(folders.open.len(), MOST);
        let closed = |to: &str, msg: &Data| {
            to == name(1).as_str() && msg.get("folder") == Some(&false.into())
        };
        until(&told, "closed", closed);
        told.lock().unwrap().clear();
        folders.receive(&host, &name(1), Data::map([("refresh", true.into())]));
        until(&told, "told again", closed);
        // A window that closes takes its own with it.
        folders.receive(&host, "", Data::map([("closed", true.into())]));
        assert!(folders.open.is_empty());
    }
}
