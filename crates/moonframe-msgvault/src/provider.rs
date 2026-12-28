//! The provider: passes what windows, agents and Settings ask to the vault.

use {
    crate::{
        archive::{Archive, Installed},
        kept::{Kept, Look},
        sample::Sample,
        vault::Vault,
        window,
    },
    moonframe_connections::{
        Act, Added, Connection, Fact, Question, Reader, Service, State, Who, shared,
    },
    moonframe_core::{Data, agent_mod},
    moonframe_packages::{paths, space::used},
    moonframe_providers::{
        Handle, Native,
        mcp::socket::{self, Listening},
        to_json,
    },
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{Arc, Mutex},
    },
};

const SERVICE: &str = "msgvault";
const ID: &str = "archive";
const TITLE: &str = "msgvault";
const ICON: &str = "archive";
const COLOR: &str = "#0ea5e9";
/// The mod that may name the chat it means: it draws them all.
const SHELL: &str = "shell";

/// Where agents' tools ask, and the socket behind it, while the provider
/// listens.
static SOCKET: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);

pub fn native() -> Box<dyn Native> {
    Box::new(Msgvault::default())
}

/// The server for the agent of the chat that writes `window`, run by `exe`,
/// while an app here has the provider and can answer.
pub fn servers(exe: &Path, window: &str) -> Vec<Value> {
    let socket = SOCKET
        .lock()
        .ok()
        .and_then(|socket| socket.as_ref().map(|(path, _)| path.clone()));
    match socket {
        Some(socket) if window::is(window) => vec![json!({
            "name": "moonframe-msgvault",
            "command": exe,
            "args": ["mcp", "msgvault", "--socket", socket, "--window", window],
            "env": [],
        })],
        _ => Vec::new(),
    }
}

/// Listens while it is there: removing the provider ends what agents could
/// ask, of the chats already running too.
#[derive(Default)]
struct Msgvault {
    vault: Option<Arc<Vault>>,
    /// In the app's connections while it runs.
    added: Option<Added>,
    listening: Option<Listening>,
}

impl Drop for Msgvault {
    fn drop(&mut self) {
        if let Some(listening) = &self.listening
            && let Ok(mut socket) = SOCKET.lock()
            && socket
                .as_ref()
                .is_some_and(|(_, own)| own == listening.own())
        {
            *socket = None;
        }
        if let Some(vault) = &self.vault {
            vault.quit();
        }
    }
}

/// What a view says; the shell says for which chat, in `board`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Heard {
    board: Option<String>,
    /// Shows the chat's list from now on.
    watch: bool,
    /// Shows it no more.
    leave: bool,
    /// Shows a message on it.
    open: Option<i64>,
    /// Saves a file of a message, or opens it.
    save: Option<Place>,
    show: Option<Place>,
    /// Ends the searches that run.
    stop: bool,
    look: Option<Look>,
    /// Makes the chat's window, showing the list.
    window: bool,
    /// The chat is gone, or another has its number.
    revoke: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    id: i64,
    file: usize,
}

impl Native for Msgvault {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let archive: Option<Box<dyn Archive>> =
            if host.settings().get("sample") == Some(&true.into()) {
                Some(Box::new(Sample))
            } else {
                Installed::find().map(|archive| Box::new(archive) as _)
            };
        host.publish_json(&match archive {
            Some(archive) => {
                self.serve(host, archive);
                json!({ "available": true })
            },
            None => json!({ "available": false, "error": "msgvault is not installed" }),
        });
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // The host's own news, such as which project a terminal is in.
        if from.is_empty() {
            return;
        }
        let problem = match (
            &self.vault,
            serde_json::from_value::<Heard>(to_json(&message)),
        ) {
            (None, _) => "msgvault is not installed".to_owned(),
            (_, Err(error)) => error.to_string(),
            (Some(vault), Ok(heard)) => match hear(vault, host, from, heard) {
                Ok(()) => return,
                Err(error) => error,
            },
        };
        let told = Data::map([
            ("state", Data::from("unavailable")),
            ("error", problem.into()),
        ]);
        host.send(from, Data::map([("listing", told)]));
    }
}

/// The chat `from` shows, if it may: a window its own, the shell any.
fn board_of(from: &str, asked: Option<String>) -> Option<String> {
    // Another view of a mod, such as a pane, is `window-3#pane-page`.
    let sender = agent_mod(from).split('#').next().unwrap_or(from);
    let board = if sent_by_shell(from) {
        asked?
    } else {
        sender.to_owned()
    };
    window::is(&board).then_some(board)
}

fn sent_by_shell(from: &str) -> bool {
    agent_mod(from).split('#').next() == Some(SHELL)
}

fn hear(vault: &Arc<Vault>, host: &Handle, from: &str, heard: Heard) -> Result<(), String> {
    let origin = host.origin();
    let shell = agent_mod(from) == SHELL;
    if let Some(window) = heard.revoke {
        if shell {
            vault.forget(&window);
        }
        return Ok(());
    }
    let board = board_of(from, heard.board)
        .filter(|board| {
            sent_by_shell(from) || window::is_own(moonframe_providers::editable(), board)
        })
        .ok_or("only a chat's own window can show what its searches found")?;
    if heard.watch {
        vault.watch(from, origin, &board);
    }
    if heard.leave {
        vault.leave(from, origin, &board);
    }
    if let Some(look) = heard.look {
        vault.look(look);
    }
    if heard.stop {
        vault.stop(&board);
    }
    if let Some(id) = heard.open {
        vault.open(from, origin, &board, id);
    }
    for (place, open) in [(heard.save, false), (heard.show, true)] {
        if let Some(Place { id, file }) = place {
            vault.file(from, origin, &board, (id, file), open);
        }
    }
    if heard.window && shell {
        let error = window::make(moonframe_providers::editable(), &board).err();
        let mut told = json!({ "window": board });
        if let Some(error) = error {
            told["error"] = json!(error);
        }
        vault.send(origin, from, &json!({ "made": told }));
    }
    Ok(())
}

impl Msgvault {
    fn serve(&mut self, host: &Handle, archive: Box<dyn Archive>) {
        let file = kept_file();
        let address = address(host.dir(), &file);
        let downloads =
            std::env::home_dir().map_or_else(paths::cache, |home| home.join("Downloads"));
        let vault = Vault::new(
            archive,
            host.clone(),
            Kept::read(file),
            (downloads, paths::cache().join("msgvault")),
            Box::new(|settled| shared().ask_unless(&question(), settled)),
            Box::new(|| shared().withdraw()),
            Box::new(|| shared().changed()),
        );
        self.added = Some(shared().add(SERVICE, Mail(Arc::clone(&vault))));
        match listen(&address, Arc::clone(&vault)) {
            Ok(listening) => {
                if let Ok(mut socket) = SOCKET.lock() {
                    *socket = Some((listening.path().to_owned(), listening.own().to_owned()));
                }
                self.listening = Some(listening);
            },
            Err(error) => tracing::warn!("agents cannot search msgvault: {error}"),
        }
        self.vault = Some(vault);
    }
}

/// The archive, as the app's connections have it.
struct Mail(Arc<Vault>);

impl Service for Mail {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        let (allowed, off) = self.0.access();
        let known = allowed || off;
        Ok(vec![Connection {
            icon: ICON.to_owned(),
            color: Some(COLOR.to_owned()),
            state: if known {
                State::Connected
            } else {
                State::Available
            },
            read_only: true,
            readers: known
                .then_some(Reader {
                    who: Who::Agents,
                    allowed,
                })
                .into_iter()
                .collect(),
            facts: vec![
                Fact::new("From", "The msgvault archive on this computer"),
                Fact::new("Kept here", "What each chat searched for"),
            ],
            ..Connection::new(ID, "mail", TITLE)
        }])
    }

    fn act(&self, _id: &str, act: Act) -> Result<(), String> {
        match act {
            Act::Allow {
                who: Who::Agents,
                allowed,
            } => self.0.allow(allowed, false),
            // A window sees what its own chat's agent found, and no more.
            Act::Allow { .. } => Err("only the app's agents read it".to_owned()),
            Act::Connect | Act::SignIn => self.0.allow(true, false),
            Act::Disconnect => self.0.allow(false, true),
            Act::Turn(_) => Err("msgvault has no switch".to_owned()),
        }
    }

    /// The archive itself, and what each chat searched for.
    fn disk(&self, _id: &str) -> Option<u64> {
        let archive = self.0.folders();
        let all = archive.iter().map(|folder| used(folder)).sum::<u64>();
        Some(all + used(&kept_file()))
    }
}

fn question() -> Question {
    Question {
        service: SERVICE.to_owned(),
        id: ID.to_owned(),
        kind: "mail".to_owned(),
        title: TITLE.to_owned(),
        icon: ICON.to_owned(),
        color: Some(COLOR.to_owned()),
        what: "your msgvault archive".to_owned(),
        promise: "It searches your whole mail archive, and can't change or send anything."
            .to_owned(),
        who: Who::Agents,
    }
}

/// Where the user's answer and each chat's searches are kept: each app has a
/// state folder of its own, and each of its profiles a file there.
fn kept_file() -> PathBuf {
    paths::state_dir().join(match moonframe_providers::profile() {
        Some(profile) => format!("msgvault-{profile}.json"),
        None => "msgvault.json".to_owned(),
    })
}

/// Where agents ask: the same across launches, as chats outlive the app, and
/// another for each app and profile, as their answers differ.
fn address(provider: &Path, kept: &Path) -> PathBuf {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    (provider, kept).hash(&mut hasher);
    socket::address(&format!("msgvault-{:016x}.sock", hasher.finish()))
}

/// What an agent asks, for the chat of `window`.
#[derive(Deserialize)]
struct Asked {
    window: String,
    #[serde(flatten)]
    tool: Tool,
}

#[derive(Deserialize)]
#[serde(tag = "tool", content = "args")]
enum Tool {
    #[serde(rename = "mail_pick")]
    Pick(Id),
    #[serde(rename = "mail_read")]
    Read(Id),
    #[serde(rename = "mail_search")]
    Search(Search),
    #[serde(rename = "mail_stop_sharing")]
    StopSharing {},
}

#[derive(Deserialize)]
struct Id {
    id: i64,
}

#[derive(Deserialize)]
struct Search {
    query: String,
    #[serde(default)]
    fresh: bool,
}

fn listen(path: &Path, vault: Arc<Vault>) -> Result<Listening, String> {
    socket::serve(path, SERVICE, move |line| {
        match serde_json::from_str::<Asked>(line)
            .map_err(|error| error.to_string())
            .and_then(|asked| answer(&vault, &asked))
        {
            Ok(text) => json!({ "text": text }),
            Err(error) => json!({ "error": error }),
        }
        .to_string()
    })
}

fn answer(vault: &Arc<Vault>, asked: &Asked) -> Result<String, String> {
    if !window::is(&asked.window) {
        return Err("only the agent of a chat can search".to_owned());
    }
    if let Tool::StopSharing {} = asked.tool {
        // However much is under way.
        vault.allow(false, false)?;
        return Ok("No agent of this app can read the archive now.".to_owned());
    }
    let _busy = vault.begin(&asked.window)?;
    match &asked.tool {
        Tool::Pick(Id { id }) => vault.pick(&asked.window, *id),
        Tool::Read(Id { id }) => vault.message(*id),
        Tool::Search(search) => vault.search(&asked.window, &search.query, search.fresh),
        Tool::StopSharing {} => Ok(String::new()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_window_shows_its_own_chat_and_the_shell_any() {
        let asked = || Some("window-7".to_owned());
        assert_eq!(board_of("shell/listing-card#a", asked()), asked());
        assert_eq!(board_of("shell", None), None);
        assert_eq!(board_of("shell", Some("notes".to_owned())), None);
        // Whatever it asks for.
        assert_eq!(
            board_of("window-3#pane-mail/listing#mail", asked()).as_deref(),
            Some("window-3")
        );
        assert_eq!(board_of("received:abc/listing", asked()), None);
        assert_eq!(board_of("saved-1", asked()), None);
    }

    #[test]
    fn what_an_agent_asks_is_read() {
        let line = json!({ "window": "window-1", "tool": "mail_search", "args": { "query": "a" } });
        let asked: Asked = serde_json::from_value(line).unwrap();
        assert!(matches!(
            asked.tool,
            Tool::Search(Search { fresh: false, .. })
        ));
        let line = json!({ "window": "window-1", "tool": "mail_stop_sharing", "args": {} });
        assert!(serde_json::from_value::<Asked>(line).is_ok());
    }

    #[test]
    fn profiles_have_their_own_address() {
        let at = |kept: &str| address(Path::new("/app/providers/msgvault"), Path::new(kept));
        assert_ne!(
            at("/state/msgvault.json"),
            at("/state/msgvault-simple.json")
        );
        assert_eq!(at("/state/msgvault.json"), at("/state/msgvault.json"));
    }
}
