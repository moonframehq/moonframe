//! Where boards are asked for. Of the user's apps that have boards, the one
//! that opened their file first keeps them; the others ask it over a socket
//! only the user can open. When it closes, the next one that asks takes over.
//!
//! That socket does whatever it is asked, for any chat, so it answers only who
//! shows the pass of the user's apps: a chat's agent has another socket, with
//! a pass of its own (see `agents`). The key is in a file beside the boards.

use {
    crate::{host::Host, store::Store},
    moonframe_providers::mcp::{
        pass,
        socket::{self, Listening},
    },
    serde_json::{Value, json},
    std::{
        fs::{File, TryLockError},
        hash::{DefaultHasher, Hash as _, Hasher as _},
        path::{Path, PathBuf},
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        thread,
        time::{Duration, Instant},
    },
};

/// How long an app that keeps the boards may take to start, or to close.
const TAKES: Duration = Duration::from_secs(5);
/// The longest question, under what a socket reads.
const LONGEST: usize = 900 * 1024;
/// Who the pass of the user's apps is for: no window has this name.
const APPS: &str = "apps";

pub struct Desk {
    file: PathBuf,
    role: Mutex<Role>,
}

enum Role {
    // keep-sorted start
    /// This app asks no more.
    Closed,
    Guest(Door),
    Host(Kept),
    /// Not known: at first, and when the app that kept them went.
    Open,
    // keep-sorted end
}

/// Held for as long as this app keeps the boards.
struct Kept {
    host: Arc<Host>,
    _listening: Option<Listening>,
    /// Locked, which the system ends however the app does.
    _lock: File,
}

/// Where another app is asked, and the pass it wants.
#[derive(Clone)]
struct Door {
    socket: PathBuf,
    pass: String,
}

impl Door {
    /// Asks once: none when nobody answers who knows the pass.
    fn ask(&self, asked: &Value) -> Option<Value> {
        let line = json!({ "pass": self.pass, "asked": asked }).to_string();
        let answer = socket::ask(&self.socket, &line).ok()?;
        serde_json::from_str(&answer).ok()
    }
}

enum Way {
    // keep-sorted start
    Guest(Door),
    Host(Arc<Host>),
    // keep-sorted end
}

impl Desk {
    /// The boards in `file`, whoever keeps them.
    pub fn new(file: &Path) -> Self {
        Self {
            file: file.to_owned(),
            role: Mutex::new(Role::Open),
        }
    }

    fn role(&self) -> MutexGuard<'_, Role> {
        self.role.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether this app keeps the boards.
    pub fn keeps(&self) -> bool {
        matches!(*self.role(), Role::Host(_))
    }

    /// Asks no more, and leaves the boards to another app.
    pub fn close(&self) {
        let role = std::mem::replace(&mut *self.role(), Role::Closed);
        if let Role::Host(kept) = role {
            // The file first, so that whoever gets the lock has it alone.
            kept.host.close();
        }
    }

    /// Asks, and waits for the answer: never on the window's thread. What
    /// was refused is an answer too, with `error`.
    pub fn ask(&self, asked: &Value) -> Result<Value, String> {
        if asked.to_string().len() > LONGEST {
            return Err("that is too much at once: send it in parts".to_owned());
        }
        let mut pause = Duration::from_millis(5);
        let mut since = Instant::now();
        loop {
            let way = self.way()?;
            let guest = matches!(way, Way::Guest(_));
            let answer = match &way {
                Way::Host(host) => host.answer(asked),
                Way::Guest(door) => {
                    // It may have waited long for a change; only from when
                    // the other app went does it count.
                    let answer = door.ask(asked);
                    if answer.is_none() && asked["ask"] == "wait" && pause.as_millis() == 5 {
                        since = Instant::now();
                    }
                    answer
                },
            };
            match answer {
                Some(answer) if answer["closed"] != true => return Ok(answer),
                _ if since.elapsed() > TAKES => {
                    return Err("the app that keeps the boards does not answer".to_owned());
                },
                _ => {},
            }
            if guest {
                let mut role = self.role();
                if matches!(*role, Role::Guest(_)) {
                    *role = Role::Open;
                }
            }
            thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(200));
        }
    }

    /// Ends the wait that was asked with `token`, wherever it waits. Told once:
    /// where there is nobody to tell, nothing waits either.
    pub(crate) fn wake(&self, token: &str) {
        let asked = json!({ "ask": "wake", "token": token });
        let way = match &*self.role() {
            Role::Guest(door) => Way::Guest(door.clone()),
            Role::Host(kept) => Way::Host(Arc::clone(&kept.host)),
            Role::Closed | Role::Open => return,
        };
        match way {
            Way::Guest(door) => door.ask(&asked),
            Way::Host(host) => host.answer(&asked),
        };
    }

    /// Asks, with what was refused as an error.
    pub(crate) fn done(&self, asked: &Value) -> Result<Value, String> {
        let answer = self.ask(asked)?;
        match answer["error"].as_str() {
            Some(error) => Err(error.to_owned()),
            None => Ok(answer),
        }
    }

    fn way(&self) -> Result<Way, String> {
        let mut role = self.role();
        if matches!(*role, Role::Open) {
            *role = self.take()?;
        }
        match &*role {
            Role::Guest(door) => Ok(Way::Guest(door.clone())),
            Role::Host(kept) => Ok(Way::Host(Arc::clone(&kept.host))),
            Role::Closed | Role::Open => Err("the app is closing".to_owned()),
        }
    }

    /// Keeps the boards, unless another app does.
    fn take(&self) -> Result<Role, String> {
        let failed = |error: std::io::Error| format!("the boards can't be opened: {error}");
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder).map_err(failed)?;
        }
        let socket = address(&self.file);
        let key = self.file.with_extension("key");
        let lock = private(&self.file.with_extension("lock")).map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => {},
            // The app that has the lock makes the key: until it did there is
            // none, and it is asked for again.
            Err(TryLockError::WouldBlock) => {
                let secret = std::fs::read_to_string(&key).unwrap_or_default();
                return Ok(Role::Guest(Door {
                    socket,
                    pass: pass::pass(&secret, APPS),
                }));
            },
            Err(TryLockError::Error(error)) => return Err(failed(error)),
        }
        private(&self.file).map_err(failed)?;
        let host = Arc::new(Host::new(Store::open(&self.file)?));
        let asked = Arc::clone(&host);
        let listening = pass::secret(&key).and_then(|secret| {
            let own = pass::pass(&secret, APPS);
            socket::serve(&socket, "boards", move |line| {
                let line: Value = serde_json::from_str(line).unwrap_or_default();
                // An app that read the key too early reads it again.
                if line["pass"].as_str() != Some(own.as_str()) {
                    return json!({ "closed": true }).to_string();
                }
                asked
                    .answer(&line["asked"])
                    .unwrap_or_else(|| json!({ "closed": true }))
                    .to_string()
            })
        });
        Ok(Role::Host(Kept {
            host,
            _listening: listening
                .inspect_err(|error| tracing::info!("boards: for this app alone: {error}"))
                .ok(),
            _lock: lock,
        }))
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.close();
    }
}

fn address(file: &Path) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    file.hash(&mut hasher);
    socket::address(&format!("boards-kept-{:016x}.sock", hasher.finish()))
}

/// Opens a file only the user reads, made if it is not there. What SQLite
/// puts beside one gets the same rights.
pub(crate) fn private(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
