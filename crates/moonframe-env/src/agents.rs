//! `moonframe mcp ssh`: the one tool agents have here, `ssh_key`, which lets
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
        io::{BufRead, Write},
        path::{Path, PathBuf},
        sync::{Arc, Mutex, PoisonError, mpsc},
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

type Tell<T> = mpsc::Sender<Result<T, String>>;

/// One question, and where its answer goes.
pub(crate) enum Ask {
    // keep-sorted start block=yes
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
    sender: Arc<Mutex<mpsc::Sender<Ask>>>,
    waker: Handle,
}

impl Asker {
    pub(crate) fn new(host: &Handle) -> (Self, mpsc::Receiver<Ask>) {
        let (sender, asks) = mpsc::channel();
        let sender = Arc::new(Mutex::new(sender));
        let waker = host.clone();
        (Self { sender, waker }, asks)
    }

    /// The provider's answer to `ask`, which is told where it goes.
    pub(crate) fn ask<T>(&self, ask: impl FnOnce(Tell<T>) -> Ask) -> Result<T, String> {
        let (tell, told) = mpsc::channel();
        self.sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(ask(tell))
            .map_err(|_| "the app is closing".to_owned())?;
        self.waker.wake();
        told.recv_timeout(ANSWERS)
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
    #[cfg(not(unix))]
    pub(crate) fn start(_host: &Handle) -> Result<Self, String> {
        Err("agents ask an app over a Unix socket so far".to_owned())
    }

    #[cfg(unix)]
    pub(crate) fn start(host: &Handle) -> Result<Self, String> {
        let (asker, asks) = Asker::new(host);
        let asks_key = asker.clone();
        let listening = socket::serve_streams(
            &address(host.dir(), host.files_dir().as_deref()),
            "ssh-key",
            move |stream, stop| {
                let chat = chats::asks(&stream);
                socket::tell(stream, stop, &|line| {
                    let chat = chat.clone().ok_or_else(|| {
                        "only a chat this app started may use its SSH key".to_owned()
                    });
                    let told = chat.and_then(|chat| {
                        let mut asked: Value =
                            serde_json::from_str(line).map_err(|error| error.to_string())?;
                        let hosts = asked["hosts"].take();
                        asks_key.ask(|tell| Ask::Key { chat, hosts, tell })
                    });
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
    server.serve(input, output, |_, args| {
        let line = json!({ "hosts": args["hosts"] });
        let told = socket::ask(socket, &line.to_string())
            .map_err(|_| "the app is not open, so its SSH key can't be reached".to_owned())?;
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
