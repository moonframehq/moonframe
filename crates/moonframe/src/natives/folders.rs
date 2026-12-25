//! The `folders` provider: folders to look through, each for the one mod
//! instance that asked and in the window it asked from. `fs` is Cabinet's:
//! one folder for a whole window, published to every mod, with moving and
//! trashing. An app whose windows are written by agents wants neither: what
//! is on the user's disk goes only to the mod that shows it to them.
//!
//! - `{ look = "<path>" }` opens a folder, or the folder of a file. The mod
//!   hears `{ folder = <as `app.fs`>, root, file? }`, then and as anything in
//!   it changes, or `{ missing = "<path>" }`.
//! - While one is open it takes what `fs` does to look around (`LOOKS`):
//!   `open_dir`, `watch`, `preview`, `thumbs`, `show_hidden`, and `open`,
//!   which opens a file in its default app. Everything that would change a
//!   file is left out, whoever asks.
//! - `{ folder = false }` says this one was closed for others, opened since:
//!   `look` opens it again.
//!
//! `[settings] readers` names the mods that may ask. Such a mod should be
//! `guarded` and offer agents nothing, so whoever places it learns nothing.
//! `app.folders = { available = true }`, and no more.

use {
    crate::{Data, Handle, Native, natives::file_session},
    moonframe_providers::{Event, Mods, Origin},
    std::{
        path::{Path, PathBuf},
        sync::Arc,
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

struct Session {
    origin: Origin,
    from: String,
    fs: Box<dyn Native>,
    host: Handle,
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
            session.fs.receive(&session.host, from, looks_only(message));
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
        let root = Data::from(root.to_string_lossy().into_owned());
        let file = file.map_or(Data::Nil, |file| file.to_string_lossy().into_owned().into());
        let settings = Data::map([
            ("start", root.clone()),
            ("writers", Data::List(vec![from.into()])),
        ]);
        let (to, sender) = (from.to_owned(), host.clone());
        let local = Handle::new(
            host.name(),
            host.dir(),
            settings,
            Arc::new(move |event| {
                if let Event::Published { data, .. } = event {
                    let told = [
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
        });
        for closed in self.open.drain(MOST.min(self.open.len())..) {
            let told = Data::map([("folder", false.into())]);
            host.send_to_origin(closed.origin, &closed.from, told);
        }
    }
}

/// The folder to open for `asked`, and the file in it when it is one.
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
    if path.is_dir() {
        return Some((path, None));
    }
    path.exists()
        .then(|| Some((path.parent()?.to_owned(), Some(path.clone()))))?
}

fn looks_only(message: Data) -> Data {
    let Data::Map(mut fields) = message else {
        return Data::Nil;
    };
    fields.retain(|key, _| LOOKS.contains(&key.as_str()));
    Data::Map(fields)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{
            fs,
            sync::Mutex,
            thread,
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
    }
}
