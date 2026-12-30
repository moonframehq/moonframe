//! What agents said, as a provider writes it: a transcript of
//! `moonkit-agent-talk` as JSON text, with everyone in it named once.

// keep-sorted start
mod play;
mod rows;
mod sequence;
// keep-sorted end

pub use {
    moonkit_agent_talk::{Access, App, Approval, Group, Kind},
    play::{replay, tally},
    rows::{GROUPS, Row, Rows, Shown},
    sequence::{Column, Sequence},
};
use {
    moonkit_agent_talk::{Agent, AgentId, Message, Party, Shared, Transcript, Words},
    serde::Deserialize,
    std::{collections::HashMap, sync::Arc},
};

/// The longest time shown, and the last (the year 9999), in milliseconds. A mod
/// may give any, and what is drawn is cut at its hours.
const LONGEST: i64 = 366 * 24 * 60 * 60 * 1000;
const LAST: i64 = 253_402_300_799_000;

#[derive(Deserialize)]
struct Written {
    from: i64,
    at: i64,
    #[serde(flatten)]
    transcript: Transcript,
}

/// What a [`Person`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    You,
    Chat(App),
    /// A sub-agent.
    Helper(App),
    /// A board, the memory, the locks.
    Thing,
    /// Someone the logs name but do not hold.
    Unknown,
}

/// One party of the messages: the user, an agent or a shared thing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub name: Arc<str>,
    pub role: Role,
    /// The chat it is or works for, by its index; its own for the others.
    pub chat: usize,
}

/// One message, its parties by their index in [`Talk::people`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The same each time the logs are read.
    pub id: Arc<str>,
    /// Milliseconds since 1970.
    pub at: i64,
    pub from: usize,
    pub to: usize,
    pub kind: Kind,
    /// On one line, as much as was kept. Empty when there were none.
    pub words: Arc<str>,
    /// There were words, which the log keeps encrypted.
    pub sealed: bool,
}

/// What was said between two times.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    /// Where it starts and when it was written, in milliseconds since 1970.
    pub from: i64,
    pub at: i64,
    pub people: Vec<Person>,
    /// In order of time.
    pub lines: Vec<Line>,
}

impl Talk {
    pub fn read(text: &str) -> Result<Self, String> {
        let written: Written = serde_json::from_str(text).map_err(|error| error.to_string())?;
        Ok(Self::new(written.transcript, written.from, written.at))
    }

    /// What `transcript` holds from `from` on, written at `at`.
    pub fn new(transcript: Transcript, from: i64, at: i64) -> Self {
        let (from, at) = span(from, at);
        let mut everyone = Everyone::new(&transcript.agents);
        let messages = transcript.messages.iter();
        let mut lines: Vec<Line> = messages
            .filter(|message| (from..=at).contains(&message.at.0))
            .map(|message| everyone.line(message))
            .collect();
        // Those of an app are in order; a provider of its own may not be.
        lines.sort_by_key(|line| line.at);
        Self {
            from,
            at,
            people: everyone.people,
            lines,
        }
    }

    /// What was worked out already; `lines` in order of time.
    pub(crate) fn of(people: Vec<Person>, lines: Vec<Line>, from: i64, at: i64) -> Self {
        let (from, at) = span(from, at);
        Self {
            from,
            at,
            people,
            lines,
        }
    }

    pub fn person(&self, at: usize) -> &Person {
        &self.people[at]
    }

    /// The chat `line` belongs to: the one whose sub-agent speaks or hears it,
    /// and between two chats the one it comes from.
    pub fn chat_of(&self, line: &Line) -> usize {
        let (from, to) = (self.person(line.from), self.person(line.to));
        let helper = |person: &Person| matches!(person.role, Role::Helper(_));
        if helper(to) && !helper(from) {
            return to.chat;
        }
        match from.role {
            Role::You | Role::Thing | Role::Unknown => to.chat,
            Role::Chat(_) | Role::Helper(_) => from.chat,
        }
    }
}

/// The time shown, cut to what can be drawn.
fn span(from: i64, at: i64) -> (i64, i64) {
    let from = from.clamp(0, LAST);
    (from, at.clamp(from, from + LONGEST))
}

struct Everyone<'a> {
    agents: HashMap<&'a AgentId, &'a Agent>,
    known: HashMap<Party, usize>,
    people: Vec<Person>,
}

impl<'a> Everyone<'a> {
    fn new(agents: &'a [Agent]) -> Self {
        Self {
            agents: agents.iter().map(|agent| (&agent.id, agent)).collect(),
            known: HashMap::new(),
            people: Vec::new(),
        }
    }

    fn line(&mut self, message: &Message) -> Line {
        let words = match &message.words {
            Words::Said(excerpt) => {
                let mut words = plain(&excerpt.text);
                if excerpt.cut {
                    words.push('…');
                }
                words
            },
            Words::Sealed | Words::Silent => String::new(),
        };
        Line {
            id: message.id.0.as_str().into(),
            at: message.at.0,
            from: self.index(&message.from),
            to: self.index(&message.to),
            kind: message.kind,
            words: words.into(),
            sealed: message.words == Words::Sealed,
        }
    }

    /// The index of `party`, and with it of all that it works for.
    fn index(&mut self, party: &Party) -> usize {
        if let Some(known) = self.known.get(party) {
            return *known;
        }
        // One after the other: a mod may give parents without end.
        let first = self.people.len();
        let mut next = party.clone();
        let chat = loop {
            // One that is its own parent, by way of others or not, ends here.
            if let Some(known) = self.known.get(&next) {
                break self.people[*known].chat;
            }
            let agent = match &next {
                Party::Agent(id) => self.agents.get(id).copied(),
                _ => None,
            };
            let (name, role) = named(&next, agent);
            let at = self.people.len();
            self.people.push(Person {
                name: name.into(),
                role,
                chat: at,
            });
            self.known.insert(next, at);
            let Some(parent) = agent.and_then(|agent| agent.parent.clone()) else {
                break at;
            };
            next = Party::Agent(parent);
        };
        for person in &mut self.people[first..] {
            person.chat = chat;
        }
        first
    }
}

fn named(party: &Party, agent: Option<&Agent>) -> (String, Role) {
    let id = match party {
        Party::User => return ("You".to_owned(), Role::You),
        Party::Shared(Shared::Board(name)) => return (one_line(name), Role::Thing),
        Party::Shared(Shared::Memory) => return ("Memory".to_owned(), Role::Thing),
        Party::Shared(Shared::Locks) => return ("Locks".to_owned(), Role::Thing),
        Party::Unknown(name) => return (one_line(name), Role::Unknown),
        // A sub-agent just asked for, whose log is not here yet.
        Party::Call(_) => return ("Sub-agent".to_owned(), Role::Unknown),
        Party::Agent(id) => id,
        // One a later Moonkit reads.
        _ => return ("Unknown".to_owned(), Role::Unknown),
    };
    let Some(agent) = agent else {
        // Named by a message, with no log of its own here.
        return (id.0.chars().take(8).collect(), Role::Unknown);
    };
    let role = if agent.parent.is_some() {
        Role::Helper(agent.app)
    } else {
        Role::Chat(agent.app)
    };
    let name = agent.name.as_deref().map(one_line);
    let name = name.filter(|name| !name.is_empty()).unwrap_or_else(|| {
        let folder = agent.folder.as_deref().unwrap_or_default();
        let folder = folder.trim_end_matches(['/', '\\']);
        let last = folder.rsplit(['/', '\\']).next().unwrap_or_default();
        let last = last.strip_prefix("worktree-").unwrap_or(last);
        match (last, role) {
            (_, Role::Helper(_)) => "Sub-agent".to_owned(),
            ("", _) => app_name(agent.app).to_owned(),
            (last, _) => last.to_owned(),
        }
    });
    (name, role)
}

pub fn app_name(app: App) -> &'static str {
    match app {
        App::Claude => "Claude Code",
        App::Codex => "Codex",
        // One a later Moonkit reads.
        _ => "Agent",
    }
}

/// The words of `text` on one line, without what lays them out: Markdown's
/// stars, ticks and headings, and the `:big[…]` marks some apps draw.
fn plain(text: &str) -> String {
    let text = &linked(text);
    let mut out = String::with_capacity(text.len());
    // How many marks are open, whose end is no word either.
    let mut open = 0_usize;
    for word in text.split_whitespace() {
        // `##` alone; `#123` is a number people say.
        if word.bytes().all(|byte| byte == b'#') {
            continue;
        }
        let before = out.len();
        if before > 0 {
            out.push(' ');
        }
        let mut rest = word;
        while let Some(letter) = rest.chars().next() {
            if let Some(after) = mark(rest) {
                open += 1;
                rest = after;
                continue;
            }
            match letter {
                '*' if rest.starts_with("**") => {
                    rest = &rest[2..];
                    continue;
                },
                '`' => {},
                ']' if open > 0 => open -= 1,
                letter => out.push(letter),
            }
            rest = &rest[letter.len_utf8()..];
        }
        if out.len() == before + usize::from(before > 0) {
            out.truncate(before);
        }
    }
    out
}

/// `text` with each `[words](address)` as its words.
fn linked(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(end) = rest.find("](") {
        let (before, after) = (&rest[..end], &rest[end + 2..]);
        // An address has no space in it, and may be cut with the text.
        let long = after.find(|letter: char| letter == ')' || letter.is_whitespace());
        let past = match long {
            Some(at) if after[at..].starts_with(')') => &after[at + 1..],
            None => "",
            Some(_) => {
                out.push_str(&rest[..end + 2]);
                rest = after;
                continue;
            },
        };
        match before.rfind('[') {
            // `:button[` opens a mark of its own, which `]` ends.
            Some(open) if !before[..open].ends_with(|one: char| one.is_ascii_lowercase()) => {
                out.push_str(&before[..open]);
                out.push_str(&before[open + 1..]);
            },
            _ => {
                out.push_str(before);
                out.push(']');
            },
        }
        rest = past;
    }
    out.push_str(rest);
    out
}

/// What follows `:name[` or `::name[` at the start of `text`.
fn mark(text: &str) -> Option<&str> {
    let name = text.strip_prefix("::").or_else(|| text.strip_prefix(':'))?;
    let end = name.find(|letter: char| !letter.is_ascii_lowercase())?;
    name[end..].strip_prefix('[').filter(|_| end > 0)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
