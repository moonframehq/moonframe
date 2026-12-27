//! The agents' logs, each read on from where it was left.

// keep-sorted start
mod claude;
mod codex;
mod pi;
// keep-sorted end

use {
    crate::turns::Turns,
    std::{
        collections::HashMap,
        env, fs,
        io::{BufRead as _, BufReader, Seek as _, SeekFrom},
        path::{Path, PathBuf},
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::UNIX_EPOCH,
    },
};

/// How many logs are read at once: the rest of the computer has work too.
const READERS: usize = 4;
const CHUNK: usize = 256 << 10;

/// The agents, each once: its id for the `chat` and `past` providers, and its
/// name for the user.
macro_rules! apps {
    ($($app:ident = $id:literal, $name:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum App {
            $($app,)*
        }

        impl App {
            pub(crate) const ALL: &[Self] = &[$(Self::$app,)*];

            pub(crate) fn id(self) -> &'static str {
                match self {
                    $(Self::$app => $id,)*
                }
            }

            pub(crate) fn name(self) -> &'static str {
                match self {
                    $(Self::$app => $name,)*
                }
            }
        }
    };
}

apps! {
    // keep-sorted start
    Claude = "claude", "Claude Code";
    Codex = "codex", "Codex";
    Pi = "pi", "Pi";
    // keep-sorted end
}

/// What a log said so far.
#[derive(Clone, Debug, Default)]
pub(crate) struct Session {
    /// The agent's own name for it.
    pub(crate) id: String,
    pub(crate) cwd: String,
    /// What the agent named it, and what the user typed first.
    pub(crate) named: Option<String>,
    pub(crate) typed: Option<String>,
    /// The id of the one that started it.
    pub(crate) parent: Option<String>,
    /// Not one the user can open: a helper within another's session, or one
    /// run for a script.
    pub(crate) closed: bool,
    /// The sessions it goes on from.
    pub(crate) after: Vec<String>,
    pub(crate) turns: Turns,
    /// When it had Sheprd make a worktree, and where: an agent that starts
    /// there right then is its own.
    pub(crate) spawned: Vec<(i64, String)>,
}

pub(crate) struct Log {
    pub(crate) app: App,
    pub(crate) session: Session,
    changed: i64,
    read: u64,
}

pub(crate) struct Logs {
    pub(crate) home: PathBuf,
    claude: PathBuf,
    codex: PathBuf,
    pi: PathBuf,
    logs: HashMap<PathBuf, Log>,
}

struct Found {
    app: App,
    path: PathBuf,
    changed: i64,
    size: u64,
}

impl Logs {
    pub(crate) fn new(home: &Path) -> Self {
        let folder = |variable: &str, usual: &str| {
            let set = env::var_os(variable).filter(|set| !set.is_empty());
            set.map_or_else(|| home.join(usual), PathBuf::from)
        };
        Self::at(
            home,
            folder("CLAUDE_CONFIG_DIR", ".claude").join("projects"),
            folder("CODEX_HOME", ".codex").join("sessions"),
            folder("PI_CODING_AGENT_DIR", ".pi/agent").join("sessions"),
        )
    }

    pub(crate) fn at(home: &Path, claude: PathBuf, codex: PathBuf, pi: PathBuf) -> Self {
        Self {
            home: home.to_owned(),
            claude,
            codex,
            pi,
            logs: HashMap::new(),
        }
    }

    pub(crate) fn roots(&self) -> [PathBuf; 3] {
        [self.claude.clone(), self.codex.clone(), self.pi.clone()]
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Log> {
        self.logs.values()
    }

    /// Reads what was added to the logs changed since `from`.
    pub(crate) fn read(&mut self, from: i64) {
        let mut found = Vec::new();
        claude::find(&self.claude, from, &mut found);
        codex::find(&self.codex, from, &mut found);
        pi::find(&self.pi, from, &mut found);
        // A log that is gone, or too old by now, is forgotten.
        let mut before = std::mem::take(&mut self.logs);
        let mut work = Vec::new();
        // The largest take longest: begun first, none is waited for alone.
        found.sort_by_key(|one| std::cmp::Reverse(one.size));
        for Found {
            app, path, changed, ..
        } in found
        {
            let log = before.remove(&path).unwrap_or_else(|| Log {
                app,
                session: Session::default(),
                changed: i64::MIN,
                read: 0,
            });
            if log.changed == changed {
                self.logs.insert(path, log);
            } else {
                work.push(Mutex::new((path, Log { changed, ..log })));
            }
        }
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..READERS.min(work.len()) {
                scope.spawn(|| {
                    while let Some(one) = work.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Ok(mut one) = one.lock() {
                            let (path, log) = &mut *one;
                            go_on(path, log);
                        }
                    }
                });
            }
        });
        for one in work {
            if let Ok((path, log)) = one.into_inner() {
                self.logs.insert(path, log);
            }
        }
    }
}

/// Reads `log` from where it was left to the end of its last whole line.
fn go_on(path: &Path, log: &mut Log) {
    let Ok(mut file) = fs::File::open(path) else {
        return;
    };
    let length = file.metadata().map_or(0, |about| about.len());
    if length < log.read {
        // Another file by the same name.
        log.read = 0;
        log.session = Session::default();
    }
    if log.read == 0 && log.app == App::Claude {
        claude::name(path, &mut log.session);
    }
    if file.seek(SeekFrom::Start(log.read)).is_err() {
        return;
    }
    let mut file = BufReader::with_capacity(CHUNK, file);
    let mut line = Vec::new();
    loop {
        line.clear();
        match file.read_until(b'\n', &mut line) {
            Ok(read) if read > 0 && line.ends_with(b"\n") => {
                log.read += read as u64;
                match log.app {
                    App::Claude => claude::line(&line, &mut log.session),
                    App::Codex => codex::line(&line, &mut log.session),
                    App::Pi => pi::line(&line, &mut log.session),
                }
            },
            _ => return,
        }
    }
}

/// The folders in `dir`.
fn folders(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    entries(dir).filter(|path| path.is_dir())
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = fs::read_dir(dir).into_iter().flatten();
    entries.filter_map(|entry| Some(entry.ok()?.path()))
}

/// Adds the logs in `dir` that changed since `from`.
fn add(app: App, dir: &Path, from: i64, found: &mut Vec<Found>) {
    for path in entries(dir) {
        if path.extension().is_none_or(|kind| kind != "jsonl") {
            continue;
        }
        let Some(about) = fs::metadata(&path).ok().filter(fs::Metadata::is_file) else {
            continue;
        };
        let modified = about.modified().ok();
        let Some(changed) = modified
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .and_then(|at| i64::try_from(at.as_millis()).ok())
        else {
            continue;
        };
        if changed >= from {
            found.push(Found {
                app,
                path,
                changed,
                size: about.len(),
            });
        }
    }
}

/// Milliseconds since 1970 of a time as the logs write it.
fn time(text: &str) -> Option<i64> {
    let at = chrono::DateTime::parse_from_rfc3339(text).ok()?;
    Some(at.timestamp_millis())
}

fn has(line: &[u8], words: &str) -> bool {
    memchr::memmem::find(line, words.as_bytes()).is_some()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
