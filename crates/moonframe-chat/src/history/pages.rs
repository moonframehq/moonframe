//! The chats a list asks for, a page at a time, newest first, and those a
//! search finds.

use {
    super::{
        day,
        db::{Db, Result, count, time},
        span::{self, Span},
        words,
    },
    chrono::Local,
    moonframe_providers::said,
    rusqlite::{Row, params_from_iter, types::Value as Sql},
    serde_json::{Value, json},
    std::collections::HashSet,
};

/// The most rows one answer holds, as one message carries only so many
/// values, and how many come when a message doesn't say.
const MOST: usize = 500;
const SOME: usize = 50;
/// The most of a search that is read, and its most words.
const MAX_SEARCH: usize = 200;
const MAX_WORDS: usize = 12;
/// How much is shown before and after what a search found, in characters.
const BEFORE: usize = 40;
const AFTER: usize = 120;

const FIELDS: &str = "n, id, cwd, title, reply, folder, favorite, unread, updated, agent,
    (SELECT count(*) FROM messages WHERE chat = n),
    (SELECT name FROM folders WHERE folders.id = folder),
    (SELECT name FROM hosts WHERE hosts.chat = n)";

/// Which chats.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Place {
    // keep-sorted start
    All,
    Favorites,
    Folder(i64),
    // keep-sorted end
}

impl Place {
    pub(super) fn read(name: &str) -> Result<Self> {
        match name {
            "recent" => Ok(Self::All),
            "favorites" => Ok(Self::Favorites),
            _ => folder(name).map(Self::Folder),
        }
    }

    pub(super) fn limits(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Favorites => " AND favorite = 1",
            Self::Folder(_) => " AND folder = ?",
        }
    }

    pub(super) fn folder(self) -> Option<Sql> {
        match self {
            Self::Folder(id) => Some(Sql::Integer(id)),
            _ => None,
        }
    }
}

/// A folder's id as mods have it, which reads like no other place's name.
pub(super) fn folder_name(id: i64) -> String {
    format!("folder-{id}")
}

pub(super) fn folder(name: &str) -> Result<i64> {
    let id = name.strip_prefix("folder-").and_then(|id| id.parse().ok());
    id.ok_or_else(|| "no such folder".into())
}

/// The rows a message asks for.
pub(super) fn limit(message: &Value) -> usize {
    message
        .get("limit")
        .and_then(Value::as_f64)
        .map_or(SOME, |limit| (limit as usize).clamp(1, MOST))
}

/// A chat as a list has it.
struct Found {
    n: i64,
    updated: i64,
    row: Value,
}

/// What a row needs that the database lacks.
pub(super) struct Now<'a> {
    pub(super) time: u64,
    /// The chats whose agent works.
    pub(super) working: &'a HashSet<String>,
}

impl Now<'_> {
    fn today(&self) -> String {
        let mut today = span::stamp(self.time, &Local);
        today.truncate("2026-03-14".len());
        today
    }

    fn read(&self, row: &Row<'_>) -> rusqlite::Result<Found> {
        let (id, updated): (String, i64) = (row.get(1)?, row.get(8)?);
        let (day, at) = day::label(time(updated), self.time, &Local);
        let folder: Option<i64> = row.get(5)?;
        let working = self.working.contains(&id);
        Ok(Found {
            n: row.get(0)?,
            updated,
            row: json!({
                "chat": id,
                "cwd": row.get::<_, String>(2)?,
                "title": row.get::<_, String>(3)?,
                "reply": row.get::<_, Option<String>>(4)?,
                "folder": folder.map(folder_name),
                "favorite": row.get::<_, bool>(6)?,
                "unread": row.get::<_, bool>(7)?,
                "working": working,
                "updated": updated,
                "day": day,
                "time": at,
                "at": span::stamp(time(updated), &Local),
                "agent": row.get::<_, String>(9)?,
                "messages": row.get::<_, i64>(10)?,
                "folder_name": row.get::<_, Option<String>>(11)?,
                "host": row.get::<_, Option<String>>(12)?,
            }),
        })
    }
}

impl Db {
    /// The page of `place`, of the days `span` if any, after `after`, an
    /// earlier page's `next`.
    pub(super) fn page(
        &self,
        (place, span): (Place, Option<Span>),
        after: Option<&str>,
        limit: usize,
        now: &Now<'_>,
    ) -> Result<Value> {
        let sql = format!("SELECT {FIELDS} FROM chats WHERE 1");
        let (found, next) = self.newest(sql, Vec::new(), (place, span), after, limit, now)?;
        let rows: Vec<Value> = found.into_iter().map(|found| found.row).collect();
        Ok(json!({ "rows": rows, "next": next, "today": now.today() }))
    }

    /// The chats `sql` with its `values` picks, of `place` and the days `span`
    /// after `after`, newest first; and the `next` page's `after`, if any.
    fn newest(
        &self,
        mut sql: String,
        mut values: Vec<Sql>,
        (place, span): (Place, Option<Span>),
        after: Option<&str>,
        limit: usize,
        now: &Now<'_>,
    ) -> Result<(Vec<Found>, Option<String>)> {
        sql.push_str(place.limits());
        values.extend(place.folder());
        if let Some(span) = span {
            let (from, before) = span.limits(&Local);
            sql.push_str(" AND updated >= ? AND updated < ?");
            values.extend([Sql::Integer(from), Sql::Integer(before)]);
        }
        if let Some(after) = after {
            let (updated, n) = after
                .split_once(':')
                .and_then(|(updated, n)| Some((updated.parse().ok()?, n.parse().ok()?)))
                .ok_or("`after` is the `next` of another page")?;
            sql.push_str(" AND (updated, n) < (?, ?)");
            values.extend([Sql::Integer(updated), Sql::Integer(n)]);
        }
        sql.push_str(" ORDER BY updated DESC, n DESC LIMIT ?");
        values.push(Sql::Integer(count(limit + 1)));
        let mut found = self.all(&sql, params_from_iter(values), |row| now.read(row))?;
        let more = found.len() > limit;
        found.truncate(limit);
        let next = found
            .last()
            .filter(|_| more)
            .map(|last| format!("{}:{}", last.updated, last.n));
        Ok((found, next))
    }

    /// The chats of `place`, of the days `span` if any, where every word of
    /// `text` was said, the last one perhaps not typed whole yet: a page of
    /// them, as [`Self::page`] has it.
    pub(super) fn search(
        &self,
        text: &str,
        within: (Place, Option<Span>),
        after: Option<&str>,
        limit: usize,
        now: &Now<'_>,
    ) -> Result<Value> {
        let terms = terms(text);
        if terms.is_empty() {
            return Ok(json!({ "hits": [], "more": false, "today": now.today() }));
        }
        let sql = format!(
            "SELECT {FIELDS} FROM chats
             WHERE n IN (SELECT rowid FROM words WHERE words MATCH ?)"
        );
        let values = vec![Sql::Text(query(&terms))];
        let (found, next) = self.newest(sql, values, within, after, limit, now)?;
        let mut hits = Vec::with_capacity(found.len());
        for mut found in found {
            if let Some([before, word, after]) = self.around(found.n, &terms)? {
                found.row["before"] = json!(before);
                found.row["found"] = json!(word);
                found.row["after"] = json!(after);
            }
            hits.push(found.row);
        }
        let more = next.is_some();
        Ok(json!({ "hits": hits, "more": more, "next": next, "today": now.today() }))
    }

    /// A page of what was said in the chat `id` (moonframe-providers' `said`).
    pub(super) fn read_chat(&self, id: &str, words: &str, at: Option<usize>) -> Result<Value> {
        let chat = self.one("SELECT n FROM chats WHERE id = ?", [id], |row| row.get(0))?;
        let said = self.messages(chat.ok_or("this chat is no longer there")?)?;
        let said: Vec<_> = said
            .into_iter()
            .map(|one| said::Said {
                user: one.user,
                text: one.text,
            })
            .collect();
        // Cut as the search cuts them, so what it found is what is marked.
        let mut wanted = Vec::new();
        let words = start(words);
        words::each(words, |word, _| {
            wanted.push(&words[word.start..word.end]);
            wanted.len() < MAX_WORDS
        });
        Ok(said::page(&said, &said::Words::new(&wanted.join(" ")), at))
    }

    /// The words around a match in the chat `n`: in the last message with all
    /// of `terms`, else with most of them. None when only its title matches.
    fn around(&self, n: i64, terms: &[String]) -> Result<Option<[String; 3]>> {
        let mut query = self
            .sqlite
            .prepare_cached("SELECT text FROM messages WHERE chat = ? ORDER BY at DESC")?;
        let mut rows = query.query([n])?;
        let mut best: Option<(usize, [String; 3])> = None;
        while let Some(row) = rows.next()? {
            let text = row.get_ref(0)?.as_str().unwrap_or_default();
            let (matched, at) = find(text, terms);
            if let Some(at) = at
                && best.as_ref().is_none_or(|(most, _)| matched > *most)
            {
                best = Some((matched, cut(text, at)));
                if matched == terms.len() {
                    break;
                }
            }
        }
        Ok(best.map(|(_, around)| around))
    }
}

/// What is read of a search's `text`.
fn start(text: &str) -> &str {
    &text[..text.floor_char_boundary(MAX_SEARCH)]
}

/// The words `text` looks for, each once but the last.
pub(super) fn terms(text: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    words::each(start(text), |_, word| {
        terms.push(word.to_owned());
        terms.len() < MAX_WORDS
    });
    terms
}

/// `terms` for SQLite. They are letters and digits alone, in quotes, so none
/// is read as an operator.
fn query(terms: &[String]) -> String {
    let quoted: Vec<String> = terms.iter().map(|term| format!("\"{term}\"")).collect();
    quoted.join(" ") + "*"
}

/// How many of `terms` are in `text`, and where the longest found first is.
fn find(text: &str, terms: &[String]) -> (usize, Option<words::Word>) {
    let mut at: Vec<Option<words::Word>> = vec![None; terms.len()];
    let last = terms.len() - 1;
    let mut left = terms.len();
    words::each(text, |word, plain| {
        for (i, term) in terms.iter().enumerate() {
            let found = plain == term || (i == last && plain.starts_with(term.as_str()));
            if found && at[i].is_none() {
                at[i] = Some(word);
                left -= 1;
            }
        }
        left > 0
    });
    let longest = (0..terms.len())
        .filter(|i| at[*i].is_some())
        .max_by_key(|i| (terms[*i].len(), std::cmp::Reverse(*i)));
    (terms.len() - left, longest.and_then(|i| at[i]))
}

/// The word `at` in `text`, with what is before and after it on one line.
fn cut(text: &str, at: words::Word) -> [String; 3] {
    let (before, after) = (&text[..at.start], &text[at.end..]);
    let from = before
        .char_indices()
        .rev()
        .nth(BEFORE - 1)
        .map_or(0, |(from, _)| from);
    let mut shown = &before[from..];
    if from > 0 {
        // From the start of a word.
        shown = shown
            .split_once(char::is_whitespace)
            .map_or(shown, |(_, rest)| rest);
    }
    let to = after
        .char_indices()
        .nth(AFTER)
        .map_or(after.len(), |(to, _)| to);
    let mut start = line(shown);
    if from > 0 {
        start.insert(0, '…');
    }
    let mut end = line(&after[..to]);
    if to < after.len() {
        end.push('…');
    }
    [start, text[at.start..at.end].to_owned(), end]
}

/// `text` with each run of spaces and line ends as one space, kept at its
/// ends, where the found word follows.
fn line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        if !c.is_whitespace() {
            line.push(c);
        } else if !line.ends_with(' ') {
            line.push(' ');
        }
    }
    line
}
