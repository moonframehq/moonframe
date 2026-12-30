//! The provider: passes what Settings and agents ask to the account.

use {
    crate::{
        gmail::{App, Asker, Gmail, Mail},
        kept::Secrets,
        server::Server,
        told,
    },
    moonframe_connections::{
        Act, Added, Connection, Fact, Question, Reader, Service, State, Who, shared,
    },
    moonframe_core::Data,
    moonframe_packages::paths,
    moonframe_providers::{
        Handle, Mods, Native,
        mcp::socket::{self, Listening},
        to_json,
    },
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex,
            atomic::{AtomicU64, AtomicUsize, Ordering},
        },
    },
};

const SERVICE: &str = "gmail";
const ID: &str = "gmail";
const TITLE: &str = "Gmail";
const ICON: &str = "mail";
const COLOR: &str = "#ea4335";
/// The longest search, in characters.
const LONGEST: usize = 500;
const ROWS: usize = 20;
const ROWS_MOST: usize = 50;
/// Most searches and messages read at once, for all agents.
const AT_ONCE: usize = 8;

/// Where agents' tools ask, while an app here has the provider, and which of
/// its starts that is. The copy of the app that has the account answers, so
/// this one may not be the one that listens.
static SOCKET: Mutex<Option<(PathBuf, u64)>> = Mutex::new(None);
static STARTS: AtomicU64 = AtomicU64::new(0);

pub fn native() -> Box<dyn Native> {
    Box::new(Provider::default())
}

/// The server for a chat's agent, run by `exe`, while an app here has the
/// provider and can answer.
pub fn servers(exe: &Path) -> Vec<Value> {
    let socket = SOCKET
        .lock()
        .ok()
        .and_then(|socket| socket.as_ref().map(|(path, _)| path.clone()));
    let Some(socket) = socket else {
        return Vec::new();
    };
    vec![json!({
        "name": "moonframe-gmail",
        "command": exe,
        "args": ["mcp", "gmail", "--socket", socket],
        "env": [],
    })]
}

#[derive(Default)]
struct Provider {
    gmail: Option<Arc<Gmail>>,
    managers: Mods,
    /// In the app's connections while it runs.
    added: Option<Added>,
    start: u64,
}

impl Drop for Provider {
    fn drop(&mut self) {
        // A reload starts the next before this one goes.
        if let Ok(mut socket) = SOCKET.lock()
            && socket
                .as_ref()
                .is_some_and(|(_, start)| *start == self.start)
        {
            *socket = None;
        }
        if let Some(gmail) = &self.gmail {
            gmail.quit();
        }
    }
}

/// What the `sign-in` component says.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Heard {
    sign_in: bool,
    fields: Fields,
    cancel: bool,
    sign_out: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Fields {
    email: String,
    password: String,
}

impl Native for Provider {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.managers = Mods::from_settings(host.settings(), "managers");
        let root = root();
        let address = address(host.dir(), &root);
        let gmail = Arc::new(Gmail::new(
            host.clone(),
            Server::gmail(),
            Box::new(Secrets::new(host.clone(), &root)),
            root,
            App {
                ask: Box::new(|settled| shared().ask_unless(&question(), settled)),
                withdraw: Box::new(|| shared().withdraw()),
                changed: Box::new(|| shared().changed()),
                serve: {
                    let address = address.clone();
                    Box::new(move |gmail| {
                        listen(&address, Arc::clone(gmail))
                            .inspect_err(|error| {
                                tracing::warn!("agents cannot search Gmail: {error}");
                            })
                            .ok()
                    })
                },
                process: std::process::id(),
            },
        ));
        self.added = Some(shared().add(SERVICE, Account(Arc::clone(&gmail))));
        self.start = STARTS.fetch_add(1, Ordering::SeqCst) + 1;
        // Agents ask over a Unix socket so far.
        if cfg!(unix)
            && let Ok(mut socket) = SOCKET.lock()
        {
            *socket = Some((address, self.start));
        }
        gmail.start();
        self.gmail = Some(gmail);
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
        if !self.managers.allows(from) {
            tracing::warn!("gmail: `{from}` may not sign in or out");
            return;
        }
        let Some(gmail) = &self.gmail else {
            return;
        };
        // Its error could quote the password.
        let Ok(heard) = serde_json::from_value::<Heard>(to_json(&message)) else {
            tracing::warn!("gmail: `{from}` said something it does not know");
            return;
        };
        let asker = Asker {
            to: from.to_owned(),
            origin: host.origin(),
        };
        if heard.sign_in {
            gmail.sign_in(asker, &heard.fields.email, &heard.fields.password);
        } else if heard.cancel {
            gmail.cancel();
        } else if heard.sign_out {
            gmail.sign_out_for(asker);
        }
    }
}

/// The account, as the app's connections have it.
pub(crate) struct Account(pub Arc<Gmail>);

impl Service for Account {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        let expired = self.0.expired();
        let state = self.0.lock();
        if let Some(why) = state.without().or(state.unread()) {
            return Err(why.to_owned());
        }
        let Some(sign_in) = &state.record.sign_in else {
            return Ok(Vec::new());
        };
        let known = state.record.allowed || state.record.off;
        Ok(vec![Connection {
            account: Some(sign_in.email.clone()),
            icon: ICON.to_owned(),
            color: Some(COLOR.to_owned()),
            state: match &state.mail.problem {
                _ if expired => State::SignIn,
                Some(problem) => State::Failed(problem.clone()),
                None => State::Connected,
            },
            read_only: true,
            readers: known
                .then_some(Reader {
                    who: Who::Agents,
                    allowed: state.record.allowed,
                })
                .into_iter()
                .collect(),
            facts: facts(&state.mail),
            ..Connection::new(ID, "mail", TITLE)
        }])
    }

    fn act(&self, _id: &str, act: Act) -> Result<(), String> {
        match act {
            Act::Allow {
                who: Who::Agents,
                allowed,
            } => self.0.allow(allowed),
            Act::Allow { .. } => Err("only the app's agents read it".to_owned()),
            Act::Disconnect => self.0.sign_out(),
            Act::Connect | Act::SignIn | Act::Turn(_) => {
                Err("Sign in on the Gmail page of Settings.".to_owned())
            },
        }
    }
}

fn facts(mail: &Mail) -> Vec<Fact> {
    let mut facts = vec![Fact::new("Kept here", kept_here(mail))];
    if mail.syncing {
        facts.push(Fact::new("Now", "Downloading, the newest first"));
    } else if let Some(checked) = mail.checked {
        facts.push(Fact::new(
            "Last checked",
            checked.format("%H:%M").to_string(),
        ));
    }
    facts
}

pub(crate) fn kept_here(mail: &Mail) -> String {
    let messages = match mail.total {
        1 => "1 message".to_owned(),
        total => format!("{} messages", grouped(total)),
    };
    if mail.bytes == 0 {
        return messages;
    }
    format!("{messages}, {}", size(mail.bytes))
}

/// `12345` as `12,345`.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut told = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            told.push(',');
        }
        told.push(digit);
    }
    told
}

fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    if megabytes < 1000.0 {
        format!("{megabytes:.1} MB")
    } else {
        format!("{:.1} GB", megabytes / 1000.0)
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
        what: "your Gmail".to_owned(),
        promise:
            "It can't send, change or delete mail. But a message made to trick it could have it put what it read in a window that loads a web page, and so send that to a stranger."
                .to_owned(),
        who: Who::Agents,
    }
}

/// The folder of the mail: each app has a state folder of its own, and each
/// of its profiles a folder there.
fn root() -> PathBuf {
    paths::state_dir().join(match moonframe_providers::profile() {
        Some(profile) => format!("gmail-{profile}"),
        None => "gmail".to_owned(),
    })
}

/// Where agents ask: the same across launches, as chats outlive the app, and
/// another for each app and profile, as their answers differ.
fn address(provider: &Path, root: &Path) -> PathBuf {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    (provider, root).hash(&mut hasher);
    socket::address(&format!("gmail-{:016x}.sock", hasher.finish()))
}

#[derive(Deserialize)]
#[serde(tag = "tool", content = "args")]
pub(crate) enum Tool {
    // keep-sorted start
    #[serde(rename = "gmail_read")]
    Read {
        id: u64,
        #[serde(default)]
        start: usize,
    },
    #[serde(rename = "gmail_search")]
    Search { query: String, limit: Option<usize> },
    #[serde(rename = "gmail_stop_sharing")]
    StopSharing {},
    // keep-sorted end
}

pub(crate) fn listen(path: &Path, gmail: Arc<Gmail>) -> Result<Listening, String> {
    let busy = AtomicUsize::new(0);
    socket::serve(path, SERVICE, move |line| {
        let told = serde_json::from_str::<Tool>(line)
            .map_err(|error| error.to_string())
            .and_then(|tool| {
                if busy.fetch_add(1, Ordering::SeqCst) >= AT_ONCE {
                    busy.fetch_sub(1, Ordering::SeqCst);
                    return Err("too much is asked at once: wait for the answers".to_owned());
                }
                let told = answer(&gmail, &tool);
                busy.fetch_sub(1, Ordering::SeqCst);
                told
            });
        match told {
            Ok(text) => json!({ "text": text }),
            Err(error) => json!({ "error": error }),
        }
        .to_string()
    })
}

pub(crate) fn answer(gmail: &Gmail, tool: &Tool) -> Result<String, String> {
    match tool {
        Tool::StopSharing {} => {
            gmail.allow(false)?;
            Ok("No agent of this app can read their Gmail now.".to_owned())
        },
        Tool::Search { query, limit } => {
            if query.trim().is_empty() || query.chars().count() > LONGEST {
                return Err(format!("`query` takes 1 to {LONGEST} characters"));
            }
            let pass = gmail.allowed()?;
            let limit = limit.unwrap_or(ROWS).clamp(1, ROWS_MOST);
            let mail = gmail.lock().mail.clone();
            let found = gmail
                .mirror
                .search(&pass.email, query, limit)
                .map_err(|error| not_yet(&mail, error.to_string()))?;
            gmail.still(&pass)?;
            Ok(told::found(&found, &note(&mail)))
        },
        Tool::Read { id, start } => {
            let pass = gmail.allowed()?;
            let (detail, files) = gmail
                .mirror
                .message(&pass.email, *id)
                .map_err(|error| error.to_string())?;
            gmail.still(&pass)?;
            Ok(told::message(&detail, &files, *start))
        },
    }
}

/// Before the first message there is no archive to open.
fn not_yet(mail: &Mail, error: String) -> String {
    if mail.total == 0 && mail.checked.is_none() {
        "none of their mail is here yet: it is being downloaded, so try again in a minute"
            .to_owned()
    } else {
        error
    }
}

/// How much of the mail was searched.
fn note(mail: &Mail) -> String {
    let kept = kept_here(&Mail {
        bytes: 0,
        ..mail.clone()
    });
    if mail.checked.is_some() {
        format!("Searched {kept}.")
    } else {
        format!("Searched {kept}, the newest; older mail may still be downloading.")
    }
}
