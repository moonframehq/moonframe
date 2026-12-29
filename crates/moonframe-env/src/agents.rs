//! `moonframe mcp ssh` serves two tools. `gpg_key` submits one commit
//! for approval with a key the user set up for agents. `ssh_key` lets
//! the chat it is asked from log in with the SSH key made for agents, makes
//! the key when there is none, and notes the hosts it works on, for the user
//! to confirm. They change nothing else: a variable says what other programs
//! do, so all others stay the user's to set.
//!
//! It asks the app over a socket only the user can open, which answers only
//! what a chat of its own runs ([`chats`](crate::chats)), and is answered on
//! the provider's own thread, so two chats never make a key each.

// Nothing listens there: see `Listens::start`.
#![cfg_attr(not(unix), allow(dead_code))]

#[cfg(unix)]
use crate::chats;
use {
    crate::{SERVER, chats::Chat},
    moonframe_providers::{
        Handle,
        mcp::{
            socket::{self, Listening},
            stdio::Server,
        },
    },
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        io::{BufRead, Write},
        path::{Path, PathBuf},
        sync::{Mutex, PoisonError, mpsc},
        time::Duration,
    },
};

/// The provider's folder.
const NAME: &str = "env";
/// How long a chat waits for the provider as the app starts.
const OPENS: Duration = Duration::from_secs(5);
/// How long the provider has to answer: the keyring may ask the user.
const ANSWERS: Duration = Duration::from_secs(20);

/// Where agents ask, and the socket behind it, while the provider listens.
static SOCKET: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);

/// Most questions waiting for the provider. A chat has at most [`PER_CHAT`]
/// here and one for each login of its key's socket, so it takes several
/// chats to fill.
const MAX_ASKS: usize = 64;

/// Most questions one chat may have open at once: the rest of the workers
/// stay for the other chats.
const PER_CHAT: usize = 4;

/// One of a chat's [`PER_CHAT`] places, until dropped.
struct Place<'a>(&'a Mutex<HashMap<u32, usize>>, u32);

impl<'a> Place<'a> {
    fn take(open: &'a Mutex<HashMap<u32, usize>>, pid: u32) -> Option<Self> {
        let mut places = open.lock().unwrap_or_else(PoisonError::into_inner);
        let taken = places.entry(pid).or_default();
        if *taken >= PER_CHAT {
            return None;
        }
        *taken += 1;
        Some(Self(open, pid))
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut places = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(taken) = places.get_mut(&self.1) {
            *taken -= 1;
            if *taken == 0 {
                places.remove(&self.1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_keeps_its_places_from_no_other() {
        let open = Mutex::new(HashMap::new());
        let held: Vec<_> = (0..PER_CHAT).map(|_| Place::take(&open, 7)).collect();
        assert!(held.iter().all(Option::is_some));
        assert!(Place::take(&open, 7).is_none());
        assert!(Place::take(&open, 8).is_some());
        drop(held);
        assert!(Place::take(&open, 7).is_some());
        assert!(open.lock().is_ok_and(|places| places.is_empty()));
    }
}

pub(crate) type Tell<T> = mpsc::Sender<Result<T, String>>;

/// One question, and where its answer goes.
pub(crate) enum Ask {
    // keep-sorted start block=yes
    Commit {
        chat: Chat,
        request: Value,
        tell: Tell<String>,
    },
    Gpg {
        chat: Chat,
        tell: Tell<String>,
    },
    /// An agent of `chat` asks for the key, which just worked on `hosts`.
    Key {
        chat: Chat,
        hosts: Value,
        tell: Tell<String>,
    },
    /// A program of the chat whose own is `pid` logs in with the key
    /// `public`, by a signature of `data`.
    Sign {
        pid: u32,
        public: String,
        data: Vec<u8>,
        tell: Tell<Vec<u8>>,
    },
    // keep-sorted end
}

/// Asks the provider, from any thread.
#[derive(Clone)]
pub(crate) struct Asker {
    sender: mpsc::SyncSender<Ask>,
    waker: Handle,
}

impl Asker {
    pub(crate) fn new(host: &Handle) -> (Self, mpsc::Receiver<Ask>) {
        let (sender, asks) = mpsc::sync_channel(MAX_ASKS);
        let waker = host.clone();
        (Self { sender, waker }, asks)
    }

    pub(crate) fn wake(&self) {
        self.waker.wake();
    }

    /// The provider's answer to `ask`, which is told where it goes.
    pub(crate) fn ask<T>(&self, ask: impl FnOnce(Tell<T>) -> Ask) -> Result<T, String> {
        let (tell, told) = mpsc::channel();
        let request = ask(tell);
        let timeout = if matches!(request, Ask::Commit { .. }) {
            crate::gpg::REVIEW + ANSWERS
        } else {
            ANSWERS
        };
        self.sender
            .try_send(request)
            .map_err(|_| "Key service busy or closed".to_owned())?;
        self.waker.wake();
        told.recv_timeout(timeout)
            .unwrap_or_else(|_| Err("the app did not answer in time".to_owned()))
    }
}

/// Questions from agents, until it is dropped.
pub(crate) struct Listens {
    listening: Listening,
    pub asker: Asker,
    pub asks: mpsc::Receiver<Ask>,
}

impl Listens {
    pub(crate) fn path(&self) -> &Path {
        self.listening.path()
    }

    #[cfg(not(unix))]
    pub(crate) fn start(_host: &Handle) -> Result<Self, String> {
        Err("agents ask an app over a Unix socket so far".to_owned())
    }

    #[cfg(unix)]
    pub(crate) fn start(host: &Handle) -> Result<Self, String> {
        let (asker, asks) = Asker::new(host);
        let asks_key = asker.clone();
        let open = Mutex::new(HashMap::new());
        let listening = socket::serve_limited(
            &address(host.dir(), host.files_dir().as_deref()),
            "ssh-key",
            16,
            move |stream, stop| {
                let Some(chat) = chats::asks(&stream) else {
                    return;
                };
                let Some(_place) = Place::take(&open, chat.pid) else {
                    return;
                };
                socket::tell(stream, stop, &|line| {
                    let told = (|| {
                        let chat = chat.clone();
                        let mut asked: Value =
                            serde_json::from_str(line).map_err(|error| error.to_string())?;
                        if asked.get("sign_commit").is_some() {
                            return asks_key.ask(|tell| Ask::Commit {
                                chat,
                                request: asked,
                                tell,
                            });
                        }
                        if asked["tool"] == "gpg_key" {
                            return asks_key.ask(|tell| Ask::Gpg { chat, tell });
                        }
                        let hosts = asked["hosts"].take();
                        asks_key.ask(|tell| Ask::Key { chat, hosts, tell })
                    })();
                    match told {
                        Ok(text) => json!({ "text": text }),
                        Err(error) => json!({ "error": error }),
                    }
                    .to_string()
                });
            },
        )?;
        let mut socket = SOCKET.lock().unwrap_or_else(PoisonError::into_inner);
        *socket = Some((listening.path().to_owned(), listening.own().to_owned()));
        drop(socket);
        Ok(Self {
            listening,
            asker,
            asks,
        })
    }
}

impl Drop for Listens {
    fn drop(&mut self) {
        let mut socket = SOCKET.lock().unwrap_or_else(PoisonError::into_inner);
        // Another instance may listen since.
        socket.take_if(|(_, own)| own == self.listening.own());
    }
}

/// Whether they can ask now.
pub(crate) fn listening() -> bool {
    SOCKET.lock().is_ok_and(|socket| socket.is_some())
}

/// The same at every launch, as chats outlive the app, and another for each
/// app and profile that runs the provider of one folder: the last to start
/// would answer the others' agents, and leave them none as it quits.
pub(crate) fn address(provider: &Path, files: Option<&Path>) -> PathBuf {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    (provider, files, moonframe_providers::profile()).hash(&mut hasher);
    socket::address(&format!("ssh-{:016x}.sock", hasher.finish()))
}

/// The server, as ACP lists one, while an app here has the provider; `exe` is
/// this program. It is told no chat's name, as the app sees which one asks. It
/// waits for a provider that starts, so never call it on the window's thread.
pub fn server(exe: &Path) -> Option<Value> {
    moonframe_providers::started(NAME, OPENS);
    let socket = SOCKET.lock().ok()?.as_ref().map(|(path, _)| path.clone())?;
    Some(json!({
        "name": SERVER,
        "command": exe,
        "args": ["mcp", "ssh", "--socket", socket],
        "env": [],
    }))
}

/// Serves requests from `input` until it ends, asking the app at `socket`.
pub fn serve(socket: &Path, input: impl BufRead, output: impl Write) -> std::io::Result<()> {
    let server = Server {
        name: SERVER,
        version: env!("CARGO_PKG_VERSION"),
        tools: tools(),
    };
    server.serve(input, output, |tool, args| {
        let line = json!({ "tool": tool, "hosts": args["hosts"] });
        let told = socket::ask_bounded(socket, &line.to_string(), ANSWERS + OPENS, 1024 * 1024)
            .map_err(|_| {
                "Only a chat this app started can reach its keys while the app is open".to_owned()
            })?;
        let told: Value =
            serde_json::from_str(&told).map_err(|_| "the app gave no answer".to_owned())?;
        match told["text"].as_str() {
            Some(text) => Ok(text.to_owned()),
            None => Err(told["error"].as_str().unwrap_or("not done").to_owned()),
        }
    })
}

pub(crate) fn tools() -> Value {
    json!([{
        "name": "gpg_key",
        "description": "Get a command to request approval for one Git commit with the dedicated agent GPG key the user enabled in Settings, Environment. Call before each authorized commit. Tell the user to review the pending commit in Settings, Environment while Git waits. The request code expires after ten minutes. Never use personal keys or bypass signing.",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
        "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
    }, {
        "name": "ssh_key",
        "description": "Lets this chat log in to the user's hosts with the SSH key made for agents: how to connect, the key's public half, and the hosts it is known to work on. The app makes the key if there is none yet, and signs the logins itself: no program is given the private half. It answers only what this chat runs, until it has not been used for 10 minutes: call this again then. Call it when a task needs one of the user's hosts, instead of making a key or using the user's own. A host takes the key once the user added its public half there. Call it with `hosts` after a first login to a host works, so later chats know once the user confirms it.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "hosts": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Hosts you just logged in to with this key, each as `host` or `user@host`. Leave out otherwise.",
                },
            },
        },
        "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
    }])
}
