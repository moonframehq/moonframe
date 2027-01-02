//! One host orders note edits. A request describes exactly the local draft
//! and its base. A second keystroke can arrive before the first reply, so
//! the next base can be the draft the writer saw, not a global revision.

use {
    crate::editing::Error,
    serde::{Deserialize, Serialize},
    std::collections::BTreeMap,
};

pub(super) const LIMIT: usize = 8192;
pub(super) const MAX_PEOPLE: usize = 8;

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Input {
    // keep-sorted start
    Edit {
        base: String,
        text: String,
        caret: usize,
    },
    Point {
        revision: u64,
        caret: Option<usize>,
    },
    // keep-sorted end
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    pub id: u32,
    pub name: String,
    /// On GitHub, once the host checked it. A typed name has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    pub caret: Option<usize>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub me: u32,
    pub revision: u64,
    pub text: Option<String>,
    pub people: Vec<Person>,
    pub reply: Option<Reply>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Applied,
    Conflict,
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 64
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

#[derive(Default)]
pub(super) struct Room {
    people: BTreeMap<u32, Person>,
    text: String,
    revision: u64,
}

impl Room {
    pub fn enter(&mut self, id: u32, name: String, login: Option<String>) -> Result<(), Error> {
        if !valid_name(&name) || self.people.len() >= MAX_PEOPLE || self.people.contains_key(&id) {
            return Err(Error::Protocol);
        }
        self.people.insert(id, Person {
            id,
            name,
            login,
            caret: None,
        });
        Ok(())
    }

    pub fn leave(&mut self, id: u32) -> bool {
        self.people.remove(&id).is_some()
    }

    pub fn frame(&self, me: u32, include_text: bool, reply: Option<Reply>) -> Frame {
        Frame {
            me,
            revision: self.revision,
            text: include_text.then(|| self.text.clone()),
            people: self.people.values().cloned().collect(),
            reply,
        }
    }

    pub fn apply(&mut self, id: u32, input: Input) -> Result<Option<Reply>, Error> {
        let person = self.people.get_mut(&id).ok_or(Error::Closed)?;
        match input {
            Input::Point { revision, caret } => {
                if caret
                    .is_none_or(|pos| revision == self.revision && self.text.is_char_boundary(pos))
                {
                    person.caret = caret;
                }
                Ok(None)
            },
            Input::Edit { base, text, caret } => {
                if base.len() > LIMIT || text.len() > LIMIT || !text.is_char_boundary(caret) {
                    return Err(Error::Protocol);
                }
                let Some((merged, position)) = merge(&base, &text, &self.text, caret) else {
                    return Ok(Some(Reply::Conflict));
                };
                let change = Splice::between(&self.text, &merged);
                for peer in self.people.values_mut() {
                    peer.caret = if peer.id == id {
                        Some(position)
                    } else {
                        peer.caret.map(|at| change.map(at))
                    };
                }
                self.text = merged;
                self.revision += 1;
                Ok(Some(Reply::Applied))
            },
        }
    }
}

// A single typed or pasted stretch, with byte offsets like ui.input.
// Treat several distant changes conservatively as one replacement.
struct Splice<'a> {
    start: usize,
    end: usize,
    insert: &'a str,
}

impl<'a> Splice<'a> {
    fn between(before: &str, after: &'a str) -> Self {
        let start = before
            .chars()
            .zip(after.chars())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        let tail = before[start..]
            .chars()
            .rev()
            .zip(after[start..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        Self {
            start,
            end: before.len() - tail,
            insert: &after[start..after.len() - tail],
        }
    }

    fn map(&self, at: usize) -> usize {
        if at <= self.start {
            return at;
        }
        self.start + self.insert.len() + at.saturating_sub(self.end)
    }
}

// Ties between inserts follow host order. A replacement touching
// another replacement is returned to its author for a decision.
fn merge(base: &str, draft: &str, current: &str, caret: usize) -> Option<(String, usize)> {
    if base == current {
        return Some((draft.to_owned(), caret));
    }
    let remote = Splice::between(base, current);
    let local = Splice::between(base, draft);
    let mut result = current.to_owned();
    let position;
    if remote.end <= local.start {
        let shift = |at: usize| at - (remote.end - remote.start) + remote.insert.len();
        result.replace_range(shift(local.start)..shift(local.end), local.insert);
        if caret >= remote.end {
            position = shift(caret);
        } else {
            position = remote.map(caret);
        }
    } else if local.end <= remote.start {
        result.replace_range(local.start..local.end, local.insert);
        let shift = |at: usize| at - (local.end - local.start) + local.insert.len();
        position = Splice {
            start: shift(remote.start),
            end: shift(remote.end),
            insert: remote.insert,
        }
        .map(caret);
    } else {
        return None;
    }
    (result.len() <= LIMIT).then_some((result, position))
}
