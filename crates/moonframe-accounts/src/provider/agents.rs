//! The agents' side: the socket their tools ask at, the pass that says which
//! window's chat asks, and what the tool that lists the accounts tells.

use {
    super::{Accounts, Asker, Event, LONGEST},
    crate::{keep::pass, mcp::SERVER, service::ALL},
    moonframe_providers::{Handle, mcp::socket},
    serde_json::{Value, json},
    std::{
        io::Write as _,
        path::{Path, PathBuf},
        sync::{
            Arc, Condvar, Mutex, PoisonError,
            atomic::{AtomicBool, AtomicU64, Ordering},
            mpsc::channel,
        },
        time::Duration,
    },
};

/// How much longer an agent's tool waits: for the request itself.
const REQUEST: Duration = Duration::from_secs(150);

/// Where agents ask, and the secret their passes are made with, while the
/// provider listens.
static LISTENS: Mutex<Option<Listens>> = Mutex::new(None);
/// Told as [`LISTENS`] or [`STARTING`] changes.
static CHANGED: Condvar = Condvar::new();
/// The app has the provider, which reads the keychain before it listens.
static STARTING: AtomicBool = AtomicBool::new(false);
/// How long a chat waits for that: the app starts one as it opens.
const STARTS: Duration = Duration::from_secs(5);

/// The provider is on its way, or no longer.
pub(super) fn starting(yes: bool) {
    // Under the lock, so a wait sees it or is told.
    let _held = LISTENS.lock();
    STARTING.store(yes, Ordering::Release);
    CHANGED.notify_all();
}

/// The secrets a pass may be made with, newest last: the record's, and one
/// used while the record could not be read, by the chats started then.
#[derive(Clone, Default)]
pub(super) struct Passes(Arc<Mutex<Vec<String>>>);

impl Passes {
    fn add(&self, secret: &str) {
        let mut secrets = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !secrets.iter().any(|one| one == secret) {
            secrets.push(secret.to_owned());
        }
    }

    fn all(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

struct Listens {
    path: PathBuf,
    own: PathBuf,
    secret: String,
}

/// The server for the agent that writes `window`, in an app that has the
/// provider, as ACP lists one; `exe` is this program.
///
/// It names the file its pass is in, never the pass: the chat program takes
/// this entry as an argument, `env` and all, which any process can list.
///
/// Waits, for a moment, on a provider that is starting: not for the main
/// thread.
pub fn servers(exe: &Path, window: &str) -> Vec<Value> {
    let Ok(listens) = LISTENS.lock() else {
        return Vec::new();
    };
    let coming =
        |listens: &mut Option<Listens>| listens.is_none() && STARTING.load(Ordering::Acquire);
    let Ok((listens, _)) = CHANGED.wait_timeout_while(listens, STARTS, coming) else {
        return Vec::new();
    };
    let Some(listens) = listens.as_ref() else {
        return Vec::new();
    };
    let file = listens
        .path
        .with_extension(format!("{}.pass", pass("file", window)));
    if let Err(error) = write_private(&file, &pass(&listens.secret, window)) {
        tracing::warn!("accounts: {window}'s agent has no tools for them: {error}");
        return Vec::new();
    }
    vec![json!({
        "name": SERVER,
        "command": exe,
        "args": ["mcp", "accounts", "--socket", listens.path, "--window", window, "--pass-file", file],
        "env": [],
    })]
}

/// Writes `text` where only the user reads it, from its first byte on; the
/// folder is the socket's, closed to others too.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    // Written whole beside it, then put in place: another chat's tools may
    // be reading the one there.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let part = path.with_extension(format!(
        "{}-{}.part",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let written = options
        .open(&part)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

impl Drop for Accounts {
    fn drop(&mut self) {
        self.end_inside();
        if let Some(listening) = &self.listening
            && let Ok(mut listens) = LISTENS.lock()
            && listens
                .as_ref()
                .is_some_and(|listens| listens.own == listening.own())
        {
            *listens = None;
        }
    }
}

impl Accounts {
    pub(crate) fn agent(
        &mut self,
        host: &Handle,
        party: &str,
        tool: &str,
        args: &Value,
        asker: Asker,
    ) {
        match tool {
            "accounts" => {
                let services: Vec<Value> = ALL
                    .iter()
                    .map(|service| {
                        let key = (party.to_owned(), service.id.to_owned());
                        json!({
                            "id": service.id,
                            "name": service.name,
                            "signed_in": self.record.accounts.contains_key(service.id),
                            "allowed": self.record.grants.contains(&key),
                            "use": service.guide,
                        })
                    })
                    .collect();
                let window = "A window you write can use one too, from its `update` or `init`: `return state, { { to = \"provider:accounts\", msg = { id = \"inbox\", request = { account = \"fastmail\", path = \"/jmap/session\" } } } }`; its `update` then hears `{ reply = \"inbox\", ok, status, body | error }`. `body` in a request is a table, or JSON text (needed for an empty list or object).";
                Self::answer(
                    host,
                    asker,
                    Ok(json!({ "services": services, "window": window })),
                );
            },
            _ => self.take(host, party, args, asker, false),
        }
    }

    /// The record was read after all: its secret's passes, which chats of an
    /// earlier run hold, are good from now on, and new chats get those.
    pub(super) fn renew_passes(&self) {
        let Some(listening) = &self.listening else {
            return;
        };
        self.passes.add(&self.record.secret);
        if let Ok(mut listens) = LISTENS.lock()
            && let Some(listens) = listens.as_mut()
            && listens.own == listening.own()
        {
            listens.secret.clone_from(&self.record.secret);
        }
    }

    /// Answers agents at a socket only the user can open.
    pub(super) fn listen(&mut self, host: &Handle) -> Result<(), String> {
        let secret = self.record.secret.clone();
        self.passes.add(&secret);
        let (sender, waker) = (Mutex::new(self.sender.clone()), host.clone());
        let name = pass("accounts", &host.dir().to_string_lossy());
        // The same across launches: chats, and the tools in them, outlive the app.
        let path = socket::address(&format!("accounts-{}.sock", &name[..16]));
        let checks = self.passes.clone();
        let listening = socket::serve(&path, "accounts", move |line| {
            let answer = heard(line, &checks.all()).and_then(|(party, tool, args)| {
                let (asker, answers) = channel();
                // Dropped as this stops waiting.
                let waits = Arc::new(());
                let event = Event::Asked {
                    party,
                    tool,
                    args,
                    asker: Asker::Agent(asker, Arc::downgrade(&waits)),
                };
                let gone = || "the app is closing".to_owned();
                sender
                    .lock()
                    .map_err(|_| gone())?
                    .send(event)
                    .map_err(|_| gone())?;
                waker.wake();
                answers
                    .recv_timeout(LONGEST + REQUEST)
                    .map_err(|_| "no answer came".to_owned())?
            });
            match answer {
                Ok(answer) => json!({ "ok": answer }),
                Err(error) => json!({ "error": error }),
            }
            .to_string()
        })?;
        if let Ok(mut listens) = LISTENS.lock() {
            *listens = Some(Listens {
                path: listening.path().to_owned(),
                own: listening.own().to_owned(),
                secret,
            });
        }
        self.listening = Some(listening);
        Ok(())
    }
}

/// What an agent's line asks, once its pass is the window's, made with one
/// of `secrets`.
pub(crate) fn heard(line: &str, secrets: &[String]) -> Result<(String, String, Value), String> {
    let asked: Value = serde_json::from_str(line).map_err(|_| "not a question".to_owned())?;
    let window = asked["window"].as_str().unwrap_or_default();
    let shown = asked["pass"].as_str().unwrap_or_default();
    if window.is_empty() || !secrets.iter().any(|secret| shown == pass(secret, window)) {
        return Err(
            "this chat's tools are from another run of the app; start a new chat".to_owned(),
        );
    }
    Ok((
        window.to_owned(),
        asked["tool"].as_str().unwrap_or_default().to_owned(),
        asked["args"].clone(),
    ))
}
