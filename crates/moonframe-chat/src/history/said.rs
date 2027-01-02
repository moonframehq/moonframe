//! What was said in a chat, without the app's brief, tools and thoughts, and
//! how what an agent tells again goes with what is kept already.

use {
    herdr_chat_protocol::{Entry, EntryId, EntryKind, Guest, Transcript},
    moonframe_chat_view::{poke, unframe, without_suggestions},
};

/// One thing said.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Said {
    pub(super) user: bool,
    pub(super) text: String,
    /// The lines at the end of `text` that name files sent with it.
    pub(super) files: usize,
    pub(super) guest: Option<Guest>,
    /// The plugin that sent it (`app:poke-chat`), when it is not the user's.
    pub(super) poke: Option<String>,
}

impl Said {
    pub(super) fn agent(text: String) -> Self {
        Self {
            user: false,
            text,
            files: 0,
            guest: None,
            poke: None,
        }
    }

    pub(super) fn user(text: String) -> Self {
        Self {
            user: true,
            ..Self::agent(text)
        }
    }
}

/// The first id of what was kept, far from those an agent's entries have:
/// these are asked for by theirs.
const KEPT_IDS: u64 = 1 << 62;

/// Whether `entry` is something somebody said.
pub(super) fn is(entry: &Entry) -> bool {
    matches!(entry.kind, EntryKind::User { .. } | EntryKind::Agent { .. })
}

pub(super) fn of(transcript: &Transcript) -> Vec<Said> {
    from_entries(&transcript.entries)
}

pub(super) fn from_entries(entries: &[Entry]) -> Vec<Said> {
    entries
        .iter()
        .filter_map(|entry| match &entry.kind {
            EntryKind::User {
                text, files, guest, ..
            } => {
                let (poke, body) = if guest.is_none() {
                    match poke::poked(text) {
                        (Some(by), body) => (Some(by.to_owned()), body),
                        (None, _) => (None, unframe(text).1),
                    }
                } else {
                    (None, text.as_str())
                };
                Some(Said {
                    user: true,
                    text: body.to_owned(),
                    files: *files,
                    guest: guest.clone(),
                    poke,
                })
            },
            EntryKind::Agent { text } => {
                Some(Said::agent(without_suggestions(text, false).into_owned()))
            },
            _ => None,
        })
        .filter(|said| !said.text.trim().is_empty())
        .collect()
}

/// `said` as a transcript's entries.
pub(super) fn entries(said: Vec<Said>) -> Vec<Entry> {
    said.into_iter()
        .zip(KEPT_IDS..)
        .map(|(said, id)| Entry {
            id: EntryId(id),
            kind: if said.user {
                EntryKind::User {
                    text: match said.poke {
                        Some(by) if said.guest.is_none() => poke::poke(&by, &said.text),
                        _ => said.text,
                    },
                    files: said.files,
                    note: None,
                    guest: said.guest,
                }
            } else {
                EntryKind::Agent { text: said.text }
            },
        })
        .collect()
}

/// How to bring what is kept up to date.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Merge {
    /// How many of those kept stay, from the first.
    pub(super) keep: usize,
    /// What comes after them.
    pub(super) add: Vec<Said>,
}

/// A prompt and what the agent answered; the first may have no prompt.
struct Turn<'a> {
    start: usize,
    all: &'a [Said],
}

impl Turn<'_> {
    fn prompt(&self) -> Option<&str> {
        self.all
            .first()
            .filter(|said| said.user)
            .map(|said| said.text.as_str())
    }
}

fn turns(all: &[Said]) -> Vec<Turn<'_>> {
    let mut starts: Vec<usize> = (0..all.len())
        .filter(|at| *at == 0 || all[*at].user)
        .collect();
    starts.push(all.len());
    starts
        .windows(2)
        .map(|pair| Turn {
            start: pair[0],
            all: &all[pair[0]..pair[1]],
        })
        .collect()
}

/// Whether two texts say the same, spaces and marks aside: an agent's own
/// record of a chat may differ in those from what was heard live.
fn same(a: &str, b: &str) -> bool {
    let letters = |text: &str| {
        let letters: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
        (!letters.is_empty()).then_some(letters)
    };
    a.trim() == b.trim() || letters(a).is_some_and(|a| Some(a) == letters(b))
}

fn letters(turn: &Turn<'_>) -> String {
    turn.all
        .iter()
        .flat_map(|said| said.text.chars())
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn same_turn(a: &Turn<'_>, b: &Turn<'_>) -> bool {
    a.all == b.all || letters(a) == letters(b)
}

fn same_prompt(a: &Turn<'_>, b: &Turn<'_>) -> bool {
    match (a.prompt(), b.prompt()) {
        (Some(a), Some(b)) => same(a, b),
        (a, b) => a == b,
    }
}

/// What to keep of `kept` and add, now that the chat program tells `told`:
/// all of the chat, or its end where it dropped the start, or, from an agent
/// that lost its session, only what is new. Nothing kept is ever dropped but
/// for a longer telling of the same.
pub(super) fn merge(kept: &[Said], told: &[Said]) -> Merge {
    let more = |keep: usize, from: usize| Merge {
        keep,
        add: told[from..].to_vec(),
    };
    if kept.is_empty() || told.is_empty() {
        return more(kept.len(), 0);
    }
    let ours = turns(kept);
    let mut theirs = turns(told);
    if theirs[0].prompt().is_none() && ours[0].prompt().is_some() {
        // The turn it is the end of lost its prompt.
        let lost = theirs.remove(0);
        if theirs.is_empty() {
            return rest(kept, lost.all);
        }
    }
    let Some((ours_at, theirs_at)) = meet(&ours, &theirs) else {
        // All of it is there already: told again without its end.
        let inside = ours
            .windows(theirs.len())
            .any(|part| part.iter().zip(&theirs).all(|(a, b)| same_turn(a, b)));
        return if inside {
            more(kept.len(), told.len())
        } else {
            more(kept.len(), 0)
        };
    };
    let (a, b) = (&ours[ours_at], &theirs[theirs_at]);
    let after = b.start + b.all.len();
    if a.all == b.all {
        return more(kept.len(), after);
    }
    let (heard, again) = (letters(a), letters(b));
    if heard.contains(&again) {
        more(kept.len(), after)
    } else if again.contains(&heard) {
        more(a.start, b.start)
    } else {
        let shared = b.all.iter().any(|said| !said.user && a.all.contains(said));
        match shared {
            true if again.len() > heard.len() => more(a.start, b.start),
            true => more(kept.len(), after),
            // The same words asked again of an agent that began anew.
            false => more(kept.len(), b.start),
        }
    }
}

/// What `told` leaves out of all that was `kept`.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Missing {
    /// How many of those kept come before it, from the first.
    pub(super) keep: usize,
    /// All of `told` is among those.
    pub(super) known: bool,
}

/// What to show over `told`, which may be all of the chat, its end, a part
/// of it, or only what is new to an agent that lost its session.
pub(super) fn missing(kept: &[Said], told: &[Said]) -> Missing {
    let before = |keep: usize| Missing { keep, known: false };
    if kept.is_empty() || told.is_empty() {
        return before(kept.len());
    }
    let ours = turns(kept);
    let mut theirs = turns(told);
    let mut lost = None;
    if theirs[0].prompt().is_none() && ours[0].prompt().is_some() {
        // The end of a turn that lost its prompt.
        lost = Some(theirs.remove(0));
    }
    let mut keep = kept.len();
    if let Some(first) = theirs.first() {
        if let Some((last, at)) = meet(&ours, &theirs) {
            let from = last.saturating_sub(at);
            let from = if same_prompt(&ours[from], first) {
                from
            } else {
                let found = ours.iter().rposition(|turn| same_prompt(turn, first));
                found.unwrap_or(from)
            };
            keep = ours[from].start;
        } else if ours
            .windows(theirs.len())
            .any(|part| part.iter().zip(&theirs).all(|(a, b)| same_turn(a, b)))
        {
            return Missing { keep, known: true };
        }
    }
    let Some(lost) = lost else {
        return before(keep);
    };
    let first = &lost.all[0].text;
    let at = kept[..keep]
        .iter()
        .rposition(|said| !said.user && same(&said.text, first));
    before(at.unwrap_or(keep))
}

/// Where the last turn kept is in what is told: their places in `ours` and
/// `theirs`.
fn meet(ours: &[Turn<'_>], theirs: &[Turn<'_>]) -> Option<(usize, usize)> {
    let last = ours.len() - 1;
    // Whole turns first: a prompt such as "Go on" may come many times.
    for whole in [true, false] {
        for from in ours.len().saturating_sub(theirs.len())..ours.len() {
            let mut pairs = ours[from..].iter().zip(theirs);
            let ends = ours.len() - from - 1;
            let fits = pairs.by_ref().enumerate().all(|(at, (a, b))| {
                if whole && at < ends {
                    same_turn(a, b)
                } else {
                    same_prompt(a, b)
                }
            });
            if fits {
                return Some((last, ends));
            }
        }
    }
    let prompt = ours[last].prompt()?;
    theirs
        .iter()
        .rposition(|turn| turn.prompt().is_some_and(|told| same(told, prompt)))
        .map(|at| (last, at))
}

/// `told` is the end of one long turn, whose start was dropped.
fn rest(kept: &[Said], told: &[Said]) -> Merge {
    let mut keep = kept.len();
    if let Some(last) = kept.last()
        && !last.user
        && told
            .iter()
            .any(|said| said.text.len() > last.text.len() && said.text.starts_with(&last.text))
    {
        keep -= 1;
    }
    Merge {
        keep,
        add: told
            .iter()
            .filter(|said| !kept[..keep].contains(said))
            .cloned()
            .collect(),
    }
}
