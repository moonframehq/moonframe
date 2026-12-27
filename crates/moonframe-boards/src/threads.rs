//! What is said about the shapes of a board: a clash, a missing fact, a
//! question. A thread is kept beside the items and never among them, so that
//! undoing a drawing leaves what was said, and no change can say something
//! for another.
//!
//! Agents get two replies each; then the thread is the user's, whose word
//! ends it. While it is theirs, no agent says more or settles it.

use {
    crate::{
        board::{Board, Refused},
        provider::YOU,
    },
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::collections::{BTreeMap, BTreeSet},
};

/// Threads of a board; the oldest settled ones make room.
const MOST: usize = 50;
/// Items one is about.
const MOST_ABOUT: usize = 8;
/// What agents may say in one, and what is kept of it at all.
const MOST_SAID: usize = 24;
const MOST_KEPT: usize = 40;
/// Replies an agent has until the user says something.
const REPLIES: usize = 2;
/// The longest title, text and choice, in bytes.
const TITLE: usize = 80;
const TEXT: usize = 1_000;
const CHOICE: usize = 60;

/// Ends the name of what was said in a chat's window: the user picked it
/// there, unless the agent that writes the window did.
pub(crate) const WINDOW: &str = "~window";
/// Why a window can't say something by itself: agents of other chats, in the
/// same thread, would take it for the user's.
pub(crate) const CONFIRM: &str = "only the user can say that here";

/// Whether `by` speaks for the user.
fn is_users(by: &str) -> bool {
    by == YOU || by.ends_with(WINDOW)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum State {
    // keep-sorted start
    /// The user said what to do, which an agent is to do.
    Answered,
    /// Agents talk it over.
    Open,
    Settled,
    /// It waits for the user.
    Yours,
    // keep-sorted end
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Said {
    /// Names it, so that sending it twice says it once.
    id: String,
    by: String,
    text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Thread {
    /// Its number on the board, which its pins show.
    pub(crate) n: u64,
    page: String,
    about: Vec<String>,
    title: String,
    state: State,
    said: Vec<Said>,
    #[serde(default)]
    choices: Vec<String>,
    /// The board's when it last changed.
    revision: u64,
}

/// What someone does to a thread.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Note {
    // keep-sorted start block=yes
    Begin {
        about: Vec<String>,
        title: String,
        text: String,
    },
    /// Leaves it to the user, who picks one of the choices or writes.
    Offer {
        thread: u64,
        text: String,
        choices: Vec<String>,
    },
    Reply {
        thread: u64,
        text: String,
        /// How much had been said when the user agreed to it, if they were
        /// asked: their word is void once there is more.
        #[serde(default)]
        after: Option<usize>,
    },
    Settle {
        thread: u64,
        #[serde(default)]
        text: String,
        /// As of a reply.
        #[serde(default)]
        after: Option<usize>,
    },
    // keep-sorted end
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Threads {
    all: BTreeMap<u64, Thread>,
    /// The number the last one got, though it may be gone.
    last: u64,
}

/// What a note came to: the thread to keep, and those that make room for it.
#[derive(Debug)]
pub(crate) struct Noted {
    pub(crate) thread: Thread,
    pub(crate) gone: Vec<u64>,
    /// Not when it was said before.
    pub(crate) new: bool,
}

impl Threads {
    pub(crate) fn kept(threads: impl IntoIterator<Item = Thread>) -> Self {
        let all: BTreeMap<u64, Thread> = threads.into_iter().map(|one| (one.n, one)).collect();
        let last = all.keys().next_back().copied().unwrap_or_default();
        Self { all, last }
    }

    /// The bytes they take, about.
    pub(crate) fn size(&self) -> usize {
        let said =
            |said: &Said| size_of::<Said>() + said.id.len() + said.by.len() + said.text.len();
        let one = |one: &Thread| size_of::<Thread>() + one.said.iter().map(said).sum::<usize>();
        self.all.values().map(one).sum()
    }

    /// Those that changed after `since`, and the numbers of all.
    pub(crate) fn read(&self, since: u64) -> (Vec<Value>, Vec<u64>) {
        let changed = self.all.values().filter(|one| one.revision > since);
        (
            changed.map(Thread::shown).collect(),
            self.all.keys().copied().collect(),
        )
    }

    /// Those someone other than `by` had the last word in after `seen`.
    pub(crate) fn news(&self, by: &str, seen: u64) -> Vec<Value> {
        let news = |one: &&Thread| {
            one.revision > seen && one.said.last().is_some_and(|said| said.by != by)
        };
        self.all.values().filter(news).map(Thread::shown).collect()
    }

    /// Makes what [`Self::draft`] came to last.
    pub(crate) fn keep(&mut self, noted: Noted) {
        for n in noted.gone {
            self.all.remove(&n);
        }
        self.last = self.last.max(noted.thread.n);
        self.all.insert(noted.thread.n, noted.thread);
    }

    /// What `note` of `by`, sent as `id`, comes to on `board`.
    pub(crate) fn draft(
        &self,
        board: &Board,
        by: &str,
        id: &str,
        note: Note,
    ) -> Result<Noted, Refused> {
        let before = |one: &&Thread| one.said.iter().any(|said| said.id == id && said.by == by);
        if let Some(thread) = self.all.values().find(before) {
            return Ok(Noted {
                thread: thread.clone(),
                gone: Vec::new(),
                new: false,
            });
        }
        let mut gone = Vec::new();
        let mut thread = match note {
            Note::Begin { about, title, text } => {
                gone = self.room()?;
                let page = page_of(board, &about)?;
                Thread {
                    n: self.last + 1,
                    page,
                    about,
                    title: line(&title, TITLE, "a title")?,
                    state: State::Open,
                    said: vec![say(id, by, &text)?],
                    choices: Vec::new(),
                    revision: 0,
                }
            },
            Note::Offer {
                thread,
                text,
                choices,
            } => {
                let mut thread = self.open(thread, by)?;
                if !(2..=4).contains(&choices.len()) {
                    return Err("give the user 2 to 4 `choices`".to_owned().into());
                }
                let choices: Vec<String> = choices
                    .iter()
                    .map(|choice| line(choice, CHOICE, "a choice"))
                    .collect::<Result<_, _>>()?;
                if choices.iter().collect::<BTreeSet<_>>().len() < choices.len() {
                    return Err("two `choices` are the same".to_owned().into());
                }
                thread.said.push(say(id, by, &text)?);
                thread.choices = choices;
                thread.state = State::Yours;
                thread
            },
            Note::Reply {
                thread,
                text,
                after,
            } => {
                let mut thread = self.open(thread, by)?;
                thread.still(after)?;
                if !is_users(by)
                    && thread
                        .replies()
                        .get(by)
                        .is_some_and(|said| *said >= REPLIES)
                {
                    return Err(format!(
                        "you replied {REPLIES} times: leave it to the user with `choices`, or settle it"
                    )
                    .into());
                }
                thread.said.push(say(id, by, &text)?);
                thread.state = if is_users(by) {
                    thread.choices.clear();
                    State::Answered
                } else if thread.is_stuck() {
                    State::Yours
                } else {
                    State::Open
                };
                thread
            },
            Note::Settle {
                thread,
                text,
                after,
            } => {
                let mut thread = self.going(thread, by)?;
                thread.still(after)?;
                let text = if text.trim().is_empty() && is_users(by) {
                    "Settled."
                } else {
                    &text
                };
                let last = say(id, by, text)?;
                // However long it is, it can end: then without a last word.
                if thread.said.len() < MOST_KEPT {
                    thread.said.push(last);
                }
                thread.choices.clear();
                thread.state = State::Settled;
                thread
            },
        };
        thread.revision = board.revision() + 1;
        Ok(Noted {
            thread,
            gone,
            new: true,
        })
    }

    /// The thread `n`, if `by` may say something there now.
    fn open(&self, n: u64, by: &str) -> Result<Thread, Refused> {
        let thread = self.going(n, by)?;
        let most = if is_users(by) {
            MOST_KEPT
        } else {
            MOST_SAID
        };
        if thread.said.len() >= most {
            return Err(format!("thread {n} is too long: settle it, and begin another").into());
        }
        Ok(thread)
    }

    /// The thread `n`, if `by` may do something with it now.
    fn going(&self, n: u64, by: &str) -> Result<Thread, Refused> {
        let Some(thread) = self.all.get(&n) else {
            return Err(format!("there is no thread {n}").into());
        };
        let why = match thread.state {
            State::Settled => format!("thread {n} is settled: begin another if there is more"),
            State::Yours if !is_users(by) => {
                format!("thread {n} is the user's to answer: go on with other work until they do")
            },
            _ if by
                .strip_suffix(WINDOW)
                .is_some_and(|chat| thread.has_others(chat)) =>
            {
                CONFIRM.to_owned()
            },
            _ => return Ok(thread.clone()),
        };
        Err(why.into())
    }

    /// Which settled ones go so that one more fits.
    fn room(&self) -> Result<Vec<u64>, Refused> {
        let over = (self.all.len() + 1).saturating_sub(MOST);
        let settled = self.all.values().filter(|one| one.state == State::Settled);
        let gone: Vec<u64> = settled.take(over).map(|one| one.n).collect();
        if gone.len() < over {
            return Err(format!("{MOST} threads are open on this board: settle some first").into());
        }
        Ok(gone)
    }
}

impl Thread {
    /// How often each agent replied since the user last said something; the
    /// first word of a thread is no reply.
    fn replies(&self) -> BTreeMap<&str, usize> {
        let mut replies = BTreeMap::new();
        for (at, said) in self.said.iter().enumerate() {
            if is_users(&said.by) {
                replies.clear();
                continue;
            }
            *replies.entry(said.by.as_str()).or_default() += usize::from(at > 0);
        }
        replies
    }

    /// Refuses if more was said than `after`.
    fn still(&self, after: Option<usize>) -> Result<(), Refused> {
        if after.is_some_and(|after| after != self.said.len()) {
            let why = "more was said while the app asked you: read it, and answer again";
            return Err(why.to_owned().into());
        }
        Ok(())
    }

    /// Whether anyone of another chat than `chat` said something.
    fn has_others(&self, chat: &str) -> bool {
        let own = |by: &str| {
            by.strip_prefix(chat)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('~'))
        };
        self.said
            .iter()
            .any(|said| said.by != YOU && !own(&said.by))
    }

    /// Whether agents had their say and still don't agree.
    fn is_stuck(&self) -> bool {
        let replies = self.replies();
        replies.len() > 1 && replies.values().all(|said| *said >= REPLIES)
    }

    pub(crate) fn shown(&self) -> Value {
        let said = |said: &Said| json!({ "by": said.by, "text": said.text });
        json!({
            "thread": self.n, "page": self.page, "about": self.about, "title": self.title,
            "state": self.state, "said": self.said.iter().map(said).collect::<Vec<_>>(),
            "choices": self.choices,
        })
    }
}

/// The page all of `about` are on, which are shapes of it.
fn page_of(board: &Board, about: &[String]) -> Result<String, Refused> {
    if !(1..=MOST_ABOUT).contains(&about.len()) {
        return Err(format!("a thread is about 1 to {MOST_ABOUT} shapes").into());
    }
    let mut pages = BTreeSet::new();
    for id in about {
        let Some(item) = board.there(id).filter(|item| item.kind() == "shape") else {
            return Err(format!("there is no shape `{id}`").into());
        };
        pages.insert(item.text("page"));
    }
    match pages.into_iter().collect::<Vec<_>>()[..] {
        [page] => Ok(page.to_owned()),
        _ => Err("the shapes of a thread are on one page".to_owned().into()),
    }
}

fn say(id: &str, by: &str, text: &str) -> Result<Said, Refused> {
    let text = text.trim();
    let odd = |c: char| c.is_control() && c != '\n';
    if text.is_empty() || text.len() > TEXT || text.contains(odd) {
        return Err(format!("say something of up to {TEXT} bytes, as `text`").into());
    }
    Ok(Said {
        id: id.to_owned(),
        by: by.to_owned(),
        text: text.to_owned(),
    })
}

/// `text` as one short line.
fn line(text: &str, most: usize, what: &str) -> Result<String, Refused> {
    let text = text.trim();
    if text.is_empty() || text.len() > most || text.contains(char::is_control) {
        return Err(format!("{what} is one line of up to {most} bytes").into());
    }
    Ok(text.to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
