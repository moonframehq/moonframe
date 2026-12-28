//! `moonframe mcp ssh`: the one tool agents have here, `ssh_key`, which tells
//! them of the SSH key made for them, makes it when there is none, and notes
//! the hosts it works on, for the user to confirm. They change nothing else: a variable says what
//! other programs do, so all others stay the user's to set.
//!
//! It asks the app over a socket only the user can open, and is answered on
//! the provider's own thread, so two chats never make a key each.

use {
    crate::SERVER,
    moonframe_providers::{
        Handle,
        mcp::{
            socket::{self, Listening},
            stdio::Server,
        },
    },
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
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
/// How long the provider has to answer: `ssh-keygen` runs meanwhile.
const ANSWERS: Duration = Duration::from_secs(20);

/// Where agents ask, and the socket behind it, while the provider listens.
static SOCKET: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);

/// What an agent asks, and who it is as the app named it when it started the
/// chat.
#[derive(Debug, Deserialize)]
pub(crate) struct Asked {
    pub agent: String,
    /// The folder it works in: a key may be given in some only.
    pub cwd: PathBuf,
    /// Where the key just worked.
    #[serde(default)]
    pub hosts: Value,
}

/// One question, and where its answer goes.
pub(crate) struct Ask {
    pub asked: Asked,
    pub tell: mpsc::Sender<Result<String, String>>,
}

/// Questions from agents, until it is dropped.
pub(crate) struct Listens {
    listening: Listening,
    pub asks: mpsc::Receiver<Ask>,
}

impl Listens {
    pub(crate) fn start(host: &Handle) -> Result<Self, String> {
        let (sender, asks) = mpsc::channel();
        let (sender, waker) = (Mutex::new(sender), host.clone());
        let listening = socket::serve(
            &address(host.dir(), host.files_dir().as_deref()),
            "ssh-key",
            move |line| {
                let told = serde_json::from_str(line)
                    .map_err(|error| error.to_string())
                    .and_then(|asked| {
                        let (tell, told) = mpsc::channel();
                        let sent = sender
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .send(Ask { asked, tell });
                        sent.map_err(|_| "the app is closing".to_owned())?;
                        waker.wake();
                        told.recv_timeout(ANSWERS)
                            .unwrap_or_else(|_| Err("the app did not answer in time".to_owned()))
                    });
                match told {
                    Ok(text) => json!({ "text": text }),
                    Err(error) => json!({ "error": error }),
                }
                .to_string()
            },
        )?;
        let mut socket = SOCKET.lock().unwrap_or_else(PoisonError::into_inner);
        *socket = Some((listening.path().to_owned(), listening.own().to_owned()));
        drop(socket);
        Ok(Self { listening, asks })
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
/// this program. The app fills in `{agent}` and `{cwd}` for each chat. It waits for a
/// provider that starts, so never call it on the window's thread.
pub fn server(exe: &Path) -> Option<Value> {
    moonframe_providers::started(NAME, OPENS);
    let socket = SOCKET.lock().ok()?.as_ref().map(|(path, _)| path.clone())?;
    Some(json!({
        "name": SERVER,
        "command": exe,
        "args": ["mcp", "ssh", "--socket", socket, "--agent", "{agent}", "--cwd", "{cwd}"],
        "env": [],
    }))
}

/// Serves requests from `input` until it ends, for `agent`, which works in
/// `cwd`, asking the app at `socket`.
pub fn serve(
    socket: &Path,
    (agent, cwd): (&str, &Path),
    input: impl BufRead,
    output: impl Write,
) -> std::io::Result<()> {
    let cwd = std::path::absolute(cwd)?;
    let server = Server {
        name: SERVER,
        version: env!("CARGO_PKG_VERSION"),
        tools: tools(),
    };
    server.serve(input, output, |_, args| {
        let line = json!({ "agent": agent, "cwd": cwd, "hosts": args["hosts"] });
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
        "description": "The SSH key made for agents to connect to the user's hosts: where it is, its public half, the hosts it is known to work on, and how to connect. The app makes one if there is none yet, and keeps it for later chats. Call it when a task needs one of the user's hosts, instead of making a key or using the user's own. A host takes the key once the user added its public half there. Call it again with `hosts` after a first login to a host works, so later chats know once the user confirms it.",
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
