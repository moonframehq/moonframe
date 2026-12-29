//! What the app's chats used and how long they worked, out of the logs their
//! agents keep. Each log is read on from where it was left, and only counts,
//! times and models are kept of it.

// keep-sorted start
mod claude;
mod codex;
mod pi;
// keep-sorted end

use {
    crate::chats::Chat,
    moonkit_tokens::{Speed, Tokens},
    serde_json::Value,
    std::{
        collections::{HashMap, HashSet},
        env, fs,
        io::{BufRead as _, BufReader, Seek as _, SeekFrom},
        path::{Path, PathBuf},
        time::UNIX_EPOCH,
    },
};

const CHUNK: usize = 256 << 10;

/// The agents whose logs are read, each once: its id for the `chat` provider,
/// and its name for the user. In the order they are drawn in.
macro_rules! agents {
    ($($agent:ident = $id:literal, $name:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(crate) enum Agent {
            $($agent,)*
        }

        impl Agent {
            pub(crate) const ALL: &[Self] = &[$(Self::$agent,)*];

            pub(crate) fn id(self) -> &'static str {
                match self {
                    $(Self::$agent => $id,)*
                }
            }

            pub(crate) fn name(self) -> &'static str {
                match self {
                    $(Self::$agent => $name,)*
                }
            }
        }
    };
}

impl Agent {
    fn of(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|agent| agent.id() == id)
    }

    /// The variable that moves its folder, where that is otherwise, in the
    /// user's own, and the folder in it with the logs.
    fn folder(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Claude => ("CLAUDE_CONFIG_DIR", ".claude", "projects"),
            Self::Codex => ("CODEX_HOME", ".codex", "sessions"),
            Self::Pi => ("PI_CODING_AGENT_DIR", ".pi/agent", "sessions"),
        }
    }
}

agents! {
    Claude = "claude", "Claude";
    Codex = "codex", "Codex";
    Pi = "pi", "Pi";
}

/// One reply of a model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reply {
    pub(crate) at: i64,
    /// The model's own id for it: a session carried on elsewhere has it again.
    pub(crate) id: Option<Box<str>>,
    pub(crate) model: Box<str>,
    pub(crate) speed: Speed,
    pub(crate) tokens: Tokens,
}

/// A prompt, and what the agent did for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Turn {
    pub(crate) at: i64,
    /// How long it took; none for one stopped, or still going.
    pub(crate) took: Option<i64>,
}

#[derive(Debug, Default)]
pub(crate) struct Events {
    pub(crate) replies: Vec<Reply>,
    pub(crate) turns: Vec<Turn>,
    open: bool,
    /// The reply that ended the last turn, whose next parts end it later.
    ended: Option<Box<str>>,
    /// What Codex said last: its model, and all it used so far.
    model: Box<str>,
    total: Option<Tokens>,
}

impl Events {
    fn begin(&mut self, at: i64) {
        self.open = true;
        self.ended = None;
        self.turns.push(Turn { at, took: None });
    }

    /// Ends the turn with the reply `id`, where replies have one: each part of
    /// it has a line of its own, and all of them say that it ends the turn.
    fn end(&mut self, at: i64, id: Option<&str>) {
        let more = id.is_some() && self.ended.as_deref() == id;
        if std::mem::take(&mut self.open) {
            self.ended = id.map(Into::into);
        } else if !more {
            return;
        }
        if let Some(turn) = self.turns.last_mut() {
            turn.took = Some(at.saturating_sub(turn.at).max(0));
        }
    }

    fn stop(&mut self) {
        self.open = false;
        self.ended = None;
    }

    fn reply(&mut self, reply: Reply) {
        if reply.tokens.is_empty() {
            return;
        }
        // Each part of a reply has a line of its own, with the reply's counts.
        match self.replies.last_mut() {
            Some(last) if last.id.is_some() && last.id == reply.id => *last = reply,
            _ => self.replies.push(reply),
        }
    }
}

pub(crate) struct Log {
    pub(crate) agent: Agent,
    /// Of an agent the chat's own agent started: its turns are not the user's.
    helper: bool,
    /// When the app got the chat.
    since: i64,
    events: Events,
    read: u64,
}

impl Log {
    /// The replies since the app got the chat.
    pub(crate) fn replies(&self) -> impl Iterator<Item = &Reply> {
        let replies = self.events.replies.iter();
        replies.filter(|reply| reply.at >= self.since)
    }

    pub(crate) fn turns(&self) -> impl Iterator<Item = &Turn> {
        let turns = self.events.turns.iter();
        turns.filter(|turn| !self.helper && turn.at >= self.since)
    }

    /// Reads from where it was left to the end of its last whole line.
    fn go_on(&mut self, path: &Path, length: u64) {
        if length < self.read {
            // Another file by the same name.
            self.read = 0;
            self.events = Events::default();
        }
        let (agent, events) = (self.agent, &mut self.events);
        self.read = lines(path, self.read, |line| match agent {
            Agent::Claude => claude::line(line, events),
            Agent::Codex => codex::line(line, events),
            Agent::Pi => pi::line(line, events),
        });
    }
}

pub(crate) struct Logs {
    /// The folders each agent's logs are in.
    roots: Vec<(Agent, PathBuf)>,
    /// Where each session's own log is.
    places: HashMap<(Agent, String), PathBuf>,
    logs: HashMap<PathBuf, Log>,
}

impl Logs {
    pub(crate) fn new(home: &Path) -> Self {
        let roots = Agent::ALL.iter().map(|agent| {
            let (variable, usual, logs) = agent.folder();
            let set = env::var_os(variable).filter(|set| !set.is_empty());
            let folder = set.map_or_else(|| home.join(usual), PathBuf::from);
            (*agent, folder.join(logs))
        });
        Self::at(roots.collect())
    }

    pub(crate) fn at(roots: Vec<(Agent, PathBuf)>) -> Self {
        Self {
            roots,
            places: HashMap::new(),
            logs: HashMap::new(),
        }
    }

    /// Looks too where the variables `set` for `agent` in the folder `cwd` have
    /// it keep its logs. Those before stay: older chats have theirs there.
    pub(crate) fn also(&mut self, agent: &str, cwd: &Path, set: &[(String, String)]) {
        let Some(agent) = Agent::of(agent) else {
            return;
        };
        let (variable, _, logs) = agent.folder();
        let Some((_, folder)) = set
            .iter()
            .find(|(name, value)| name == variable && !value.is_empty())
        else {
            return;
        };
        let root = (agent, cwd.join(folder).join(logs));
        if !self.roots.contains(&root) {
            self.roots.push(root);
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Log> {
        self.logs.values()
    }

    /// Reads what was added to the logs of `chats` that changed since `from`.
    pub(crate) fn read(&mut self, chats: &[Chat], from: i64) {
        self.find(chats);
        let mut before = std::mem::take(&mut self.logs);
        for chat in chats {
            let Some(agent) = Agent::of(&chat.agent) else {
                continue;
            };
            let Some(path) = self.places.get(&(agent, chat.session.clone())) else {
                continue;
            };
            let helpers = match agent {
                Agent::Claude => files(&path.with_extension("").join("subagents")),
                Agent::Codex | Agent::Pi => Vec::new(),
            };
            let own = std::iter::once((path.clone(), false));
            for (path, helper) in own.chain(helpers.into_iter().map(|path| (path, true))) {
                let mut log = before.remove(&path).unwrap_or_else(|| Log {
                    agent,
                    helper,
                    since: chat.since,
                    events: Events::default(),
                    read: 0,
                });
                if let Some((changed, length)) = state(&path)
                    && changed >= from
                    && length != log.read
                {
                    log.go_on(&path, length);
                }
                self.logs.insert(path, log);
            }
        }
    }

    /// Looks for the logs of the chats that have none yet, by name.
    fn find(&mut self, chats: &[Chat]) {
        self.places.retain(|_, path| path.is_file());
        for agent in Agent::ALL {
            let missing: HashSet<&str> = chats
                .iter()
                .filter(|chat| chat.agent == agent.id())
                .filter(|chat| !self.places.contains_key(&(*agent, chat.session.clone())))
                .map(|chat| &*chat.session)
                .collect();
            if missing.is_empty() {
                continue;
            }
            // How many folders deep the logs are.
            let depth = match agent {
                Agent::Codex => 3,
                Agent::Claude | Agent::Pi => 1,
            };
            let roots = self.roots.iter().filter(|(of, _)| of == agent);
            let mut dirs: Vec<PathBuf> = roots.map(|(_, root)| root.clone()).collect();
            for _ in 0..depth {
                dirs = dirs.iter().flat_map(|dir| folders(dir)).collect();
            }
            for path in dirs.iter().flat_map(|dir| files(dir)) {
                let stem = path.file_stem().and_then(|stem| stem.to_str());
                let session = stem.and_then(|stem| match agent {
                    Agent::Claude => Some(stem),
                    Agent::Codex => stem.get("rollout-2026-01-01T00-00-00-".len()..),
                    Agent::Pi => stem.split_once('_').map(|(_, session)| session),
                });
                if let Some(session) = session.filter(|session| missing.contains(session)) {
                    self.places.insert((*agent, session.to_owned()), path);
                }
            }
        }
    }
}

/// Gives `each` whole line of the file at `path` from byte `from` on, and
/// says where the last of them ended.
fn lines(path: &Path, from: u64, mut each: impl FnMut(&[u8])) -> u64 {
    let Ok(mut file) = fs::File::open(path) else {
        return from;
    };
    if file.seek(SeekFrom::Start(from)).is_err() {
        return from;
    }
    let mut file = BufReader::with_capacity(CHUNK, file);
    let (mut line, mut end) = (Vec::new(), from);
    loop {
        line.clear();
        match file.read_until(b'\n', &mut line) {
            Ok(read) if read > 0 && line.ends_with(b"\n") => {
                end += read as u64;
                each(&line);
            },
            _ => return end,
        }
    }
}

/// When a file changed last, and its length.
fn state(path: &Path) -> Option<(i64, u64)> {
    let about = fs::metadata(path).ok()?;
    let changed = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((i64::try_from(changed.as_millis()).ok()?, about.len()))
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = fs::read_dir(dir).into_iter().flatten();
    entries.filter_map(|entry| Some(entry.ok()?.path()))
}

/// The folders in `dir`.
fn folders(dir: &Path) -> Vec<PathBuf> {
    entries(dir).filter(|path| path.is_dir()).collect()
}

/// The logs in `dir`.
fn files(dir: &Path) -> Vec<PathBuf> {
    entries(dir)
        .filter(|path| path.extension().is_some_and(|kind| kind == "jsonl"))
        .collect()
}

/// Milliseconds since 1970 of a time as the logs write it.
fn time(text: &str) -> Option<i64> {
    let at = chrono::DateTime::parse_from_rfc3339(text).ok()?;
    Some(at.timestamp_millis())
}

/// The count under `key`; none is zero.
fn count(value: &Value, key: &str) -> i64 {
    value[key].as_i64().unwrap_or_default()
}

fn has(line: &[u8], words: &str) -> bool {
    memchr::memmem::find(line, words.as_bytes()).is_some()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
