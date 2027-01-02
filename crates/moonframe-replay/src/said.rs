//! What was said in chats is not written down again in the log of a day. In
//! the chats' data (`app.chat`) each message's text is replaced by how much of
//! it showed and a mark to find it by in the app's own history of chats, so a
//! chat deleted there is gone from the replay too. What an agent thought, ran
//! and asked is in no history: it is left out, and a replay shows only that it
//! did.

// keep-sorted start
mod prose;
mod put_back;
// keep-sorted end

pub use put_back::{Back, Said, Texts};

use {
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
};

/// The field a message's text is replaced with.
const SAID: &str = "said";
/// Stands in the log for a line cut from the messages.
const CUT: &str = "cut";
/// What a text cut to a size ends with, or begins with.
const ELLIPSIS: char = '…';
/// An answer that begins with `…` and is at least this many bytes is the end
/// of a longer one; a shorter one began so itself.
const TAIL: usize = 200;

/// FNV-1a: only to find a text again among those of one chat.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Hash(u64);

impl Hash {
    pub fn of(text: &str) -> Self {
        Self(text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        }))
    }
}

/// Who said a message.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum By {
    User,
    Agent,
}

/// Which part of a message showed.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// All of it.
    Whole,
    /// Its beginning, while more was coming in.
    Coming,
    /// Its beginning, then `…`.
    Head,
    /// `…`, then its end.
    Tail,
}

/// How much of a message showed, and what finds it again.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Mark {
    pub part: Part,
    /// How many characters, without the `…`.
    #[serde(rename = "said")]
    pub shown: usize,
    /// Of those characters.
    pub hash: Hash,
}

impl Mark {
    fn of(by: By, text: &str, streaming: bool) -> Self {
        let tail = text
            .strip_prefix(ELLIPSIS)
            .filter(|_| by == By::Agent && text.len() >= TAIL);
        let (part, words) = match (tail, streaming, text.strip_suffix(ELLIPSIS)) {
            (Some(words), ..) => (Part::Tail, words),
            (None, true, _) => (Part::Coming, text),
            (None, false, Some(words)) => (Part::Head, words),
            (None, false, None) => (Part::Whole, text),
        };
        Self {
            part,
            shown: words.chars().count(),
            hash: Hash::of(words),
        }
    }

    /// Whether this is of `text`, a whole message.
    pub fn is_of(&self, text: &str) -> bool {
        let words = match self.part {
            Part::Whole => Some(text),
            Part::Coming | Part::Head => first(text, self.shown),
            Part::Tail => last(text, self.shown),
        };
        words.is_some_and(|words| Hash::of(words) == self.hash)
    }

    /// What finds the message best: all of it, else the most of it.
    fn worth(&self) -> (bool, usize) {
        (self.part == Part::Whole, self.shown)
    }
}

/// The first `count` characters of `text`, if it has them.
fn first(text: &str, count: usize) -> Option<&str> {
    let mut ends = text.char_indices().map(|(at, _)| at).chain([text.len()]);
    ends.nth(count).map(|end| &text[..end])
}

/// The last `count` characters of `text`, if it has them.
fn last(text: &str, count: usize) -> Option<&str> {
    let Some(before) = count.checked_sub(1) else {
        return Some("");
    };
    let (start, _) = text.char_indices().rev().nth(before)?;
    Some(&text[start..])
}

/// How the lines a list of chats shows are cut from messages, so that the log
/// need not hold them.
#[derive(Clone, Copy)]
pub struct Cut {
    /// `view.last`, of the last message: whether the user's, and its text.
    pub last: fn(bool, &str) -> Option<String>,
    /// `view.reply`, of the last answer.
    pub reply: fn(&str) -> Option<String>,
}

/// A message of a chat.
struct Message<'a> {
    chat: &'a str,
    key: &'a str,
    by: By,
    row: &'a mut serde_json::Map<String, Value>,
}

/// Runs `f` on every message in the chats' data.
fn messages(chats: &mut Value, mut f: impl FnMut(Message<'_>)) {
    for chat in each_chat(chats) {
        let Some(id) = chat.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let rows = chat.pointer_mut("/view/rows").and_then(Value::as_array_mut);
        for row in rows.into_iter().flatten().filter_map(Value::as_object_mut) {
            let Some(by) = by(row.get("type")) else {
                continue;
            };
            let Some(key) = row.get("key").and_then(Value::as_str).map(str::to_owned) else {
                continue;
            };
            f(Message {
                chat: &id,
                key: &key,
                by,
                row,
            });
        }
    }
}

/// Whose message a row of this type is, if it is one.
fn by(kind: Option<&Value>) -> Option<By> {
    match kind?.as_str()? {
        "user" => Some(By::User),
        "answer" => Some(By::Agent),
        _ => None,
    }
}

fn each_chat(chats: &mut Value) -> impl Iterator<Item = &mut Value> {
    chats
        .get_mut("chats")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
}

/// `view.last` and `view.reply` of a chat, as its messages have them.
fn lines(chat: &Value, cut: Cut) -> [(&'static str, Option<String>); 2] {
    let rows = chat.pointer("/view/rows").and_then(Value::as_array);
    let said = |row: &Value| Some((by(row.get("type"))?, row.get("text")?.as_str()?.to_owned()));
    let mut said = rows.into_iter().flatten().rev().filter_map(said).peekable();
    let last = said
        .peek()
        .and_then(|(by, text)| (cut.last)(*by == By::User, text));
    let reply = said
        .find(|(by, text)| *by == By::Agent && !text.trim().is_empty())
        .and_then(|(_, text)| (cut.reply)(&text));
    [("last", last), ("reply", reply)]
}

/// Takes what was said, thought, run and asked out of the chats' data.
pub fn take_out(chats: &mut Value, cut: Cut) {
    for chat in each_chat(chats) {
        for (field, line) in lines(chat, cut) {
            let Some(held) = chat.pointer_mut(&format!("/view/{field}")) else {
                continue;
            };
            // A line that would not come out the same is of something else.
            *held = match (&*held, line) {
                (Value::Null, _) => Value::Null,
                (Value::String(held), Some(line)) if *held == line => json!({ CUT: true }),
                _ => prose::HIDDEN.into(),
            };
        }
    }
    messages(chats, |message| {
        let Some(Value::String(text)) = message.row.get("text") else {
            return;
        };
        let streaming = message.row.get("streaming") == Some(&Value::Bool(true));
        let mark = Mark::of(message.by, text, streaming);
        let mark = serde_json::to_value(mark).unwrap_or_default();
        message.row.insert("text".to_owned(), mark);
    });
    prose::hide(chats);
}

/// Whether `new` is `old` but for more of an answer that was coming in.
pub fn only_more(old: &Value, new: &Value) -> bool {
    match (old, new) {
        (Value::Object(old), Value::Object(new)) => {
            let coming = |fields: &serde_json::Map<String, Value>| {
                fields.contains_key(SAID) && fields.get("part") == Some(&json!(Part::Coming))
            };
            (coming(old) && coming(new))
                || (old.len() == new.len()
                    && old
                        .iter()
                        .zip(new)
                        .all(|((key, old), (other, new))| key == other && only_more(old, new)))
        },
        (Value::Array(old), Value::Array(new)) => {
            old.len() == new.len() && old.iter().zip(new).all(|(old, new)| only_more(old, new))
        },
        _ => old == new,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
