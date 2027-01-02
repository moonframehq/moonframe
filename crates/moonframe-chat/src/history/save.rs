//! Keeping what was said, as turns finish.

use {
    super::{
        claude,
        db::{Db, Record, Result, sql},
        said::{self, Said},
    },
    herdr_chat_protocol::{Entry, EntryId, EntryKind, Status, Transcript},
    moonframe_chat_view::Limits,
    rusqlite::params,
};

/// The longest title made of a prompt, in characters.
const MAX_TITLE: usize = 120;

/// Why what was said is kept now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum When {
    // keep-sorted start
    /// The user sent a prompt, or the app closes while a turn runs.
    During,
    /// The agent finished a turn.
    Finished,
    /// The chat program told all of it: as the app started, or a chat did.
    Told,
    // keep-sorted end
}

/// A chat's words, on their way to be kept.
#[derive(Clone, Debug)]
pub(crate) struct Words {
    pub(super) record: Record,
    pub(super) said: Vec<Said>,
    /// What its session is called.
    pub(super) title: Option<String>,
    pub(super) when: When,
    /// The user is looking at it.
    pub(super) seen: bool,
}

impl Words {
    /// These, which are not kept yet, and `newer` of the same chat, as one:
    /// keeping it does what keeping both would.
    pub(super) fn then(self, newer: Self) -> Self {
        let merge = said::merge(&self.said, &newer.said);
        let mut said = self.said;
        said.truncate(merge.keep);
        said.extend(merge.add);
        // A turn that finished, or the first telling, still counts after a
        // prompt or a title that came later.
        let (when, seen) = match (self.when, newer.when) {
            (When::Finished, When::Told) | (_, When::During) => {
                (self.when, self.seen || newer.seen)
            },
            _ => (newer.when, newer.seen),
        };
        Self {
            record: newer.record,
            said,
            title: newer.title.or(self.title),
            when,
            seen,
        }
    }
}

impl Db {
    pub(super) fn save(&self, words: &Words, now: u64) -> Result<()> {
        self.whole(|db| {
            db.add(&words.record, now)?;
            let found = db.one(
                "SELECT n, heard, title FROM chats WHERE id = ?",
                [&words.record.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            let Some((n, heard, title)): Option<(i64, i64, String)> = found else {
                return Ok(());
            };
            let kept = db.messages(n)?;
            let merge = said::merge(&kept, &words.said);
            let grew = !merge.add.is_empty();
            if grew {
                db.say(n, merge.keep, &merge.add)?;
            }
            let all: Vec<&Said> = kept[..merge.keep].iter().chain(&merge.add).collect();
            let named = match db.name_of(n)? {
                Some(name) => {
                    if let Some(title) = &words.title {
                        db.was(n, title)?;
                    }
                    name
                },
                None => words
                    .title
                    .clone()
                    .or_else(|| title.is_empty().then(|| first_line(&all)).flatten())
                    .unwrap_or_else(|| title.clone()),
            };
            if grew || named != title {
                db.index(n, &named, &all)?;
                db.run(
                    "UPDATE chats SET title = ?, reply = ? WHERE n = ?",
                    params![named, reply(&all), n],
                )?;
            }
            // The first telling of a chat from before the history is not new.
            let told = words.when == When::Told;
            if told && heard != 1 {
                let session = words.record.session.as_deref();
                let session = session.filter(|_| words.record.agent == "claude");
                if let Some(last) = session.and_then(claude::last) {
                    db.touch(n, last)?;
                }
            } else if grew {
                db.touch(n, now)?;
            }
            if !all.is_empty() {
                db.run("UPDATE chats SET heard = 1 WHERE n = ?", [n])?;
            }
            let finished = match words.when {
                When::Finished => true,
                When::Told => heard == 1 && merge.add.iter().any(|said| !said.user),
                When::During => false,
            };
            if words.seen || finished {
                db.run("UPDATE chats SET unread = ? WHERE n = ?", params![
                    !words.seen,
                    n
                ])?;
            }
            Ok(())
        })
    }

    /// Takes in `said` in the chat `n` from before the history, `last` being
    /// when; false when that is known by now.
    pub(super) fn take(&self, n: i64, said: &[Said], last: u64) -> Result<bool> {
        self.whole(|db| {
            let title = db.one(
                "SELECT title FROM chats WHERE n = ? AND heard = 0",
                [n],
                |row| row.get::<_, String>(0),
            )?;
            let Some(title) = title else {
                return Ok(false);
            };
            let all: Vec<&Said> = said.iter().collect();
            let title = match title.is_empty() {
                true => first_line(&all).unwrap_or_default(),
                false => title,
            };
            db.say(n, 0, said)?;
            db.index(n, &title, &all)?;
            db.run(
                "UPDATE chats SET title = ?1, reply = ?2, heard = 1, updated = max(updated, ?3),
                    aged = max(aged, ?3) WHERE n = ?4",
                params![title, reply(&all), sql(last), n],
            )?;
            Ok(true)
        })
    }

    /// Something was said in the chat `n` at `now`. A clock that was set back
    /// doesn't make it old: it counts as said no earlier than any other.
    pub(super) fn touch(&self, n: i64, now: u64) -> Result<()> {
        self.run(
            "UPDATE chats SET updated = ?1, aged = max(?1, (SELECT max(aged) FROM chats))
             WHERE n = ?2",
            params![sql(now), n],
        )?;
        Ok(())
    }
}

/// What the user asked first, as a title.
pub(super) fn first_line(said: &[&Said]) -> Option<String> {
    let line = said
        .iter()
        .find(|said| said.user)?
        .text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    Some(line.chars().take(MAX_TITLE).collect())
}

/// The opening of the agent's last answer, as a chat's `view` has it.
pub(super) fn reply(said: &[&Said]) -> Option<String> {
    let last = said.iter().rev().find(|said| !said.user)?;
    let transcript = Transcript {
        status: Status::Idle,
        entries: vec![Entry {
            id: EntryId(1),
            kind: EntryKind::Agent {
                text: last.text.clone(),
            },
        }],
        ..Transcript::default()
    };
    moonframe_chat_view::prepare(&transcript, &Limits::SHORT).reply
}
