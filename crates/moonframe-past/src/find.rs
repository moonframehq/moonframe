//! Long looks through the chats, done a chat at a time so that another
//! question, or the app closing, never waits for the end of one.

use {
    crate::{
        apps::{self, Found, Look},
        list::{List, Row},
    },
    chrono::{DateTime, Days, Local},
    moonframe_providers::said::{Said, Words},
    regex::bytes::RegexBuilder,
    serde_json::{Map, Value, json},
    std::{
        collections::VecDeque,
        time::{Duration, Instant},
    },
};

/// The most chats one look finds: as many as a window can hold.
const MOST: usize = 5000;
/// What is found is told this often, or once there are so many.
const OFTEN: Duration = Duration::from_millis(120);
const MANY: usize = 200;
/// The most of a chat's messages and letters that are read to be shown.
const LONGEST: usize = 20_000;
const LETTERS: usize = 32 << 20;

/// A look: what to say next, or nothing for one that found nothing new, and
/// whether that was all.
pub(crate) struct Step {
    pub(crate) says: Option<Value>,
    pub(crate) done: bool,
}

/// `find`: the chats of some days, agents and projects, and where some words
/// were said in them.
pub(crate) struct Find {
    left: VecDeque<Found>,
    total: usize,
    title: String,
    project: String,
    /// Each row says its chat's folder.
    folders: bool,
    words: Words,
    look: Look,
    rows: Vec<Value>,
    found: usize,
    /// How far back it got.
    reached: Option<i64>,
    told: Instant,
}

impl Find {
    pub(crate) fn new(message: &Value, list: &List) -> Result<Self, String> {
        let text = |key: &str| message.get(key).and_then(Value::as_str);
        let part = |key: &str| text(key).unwrap_or_default().trim().to_lowercase();
        let (from, to) = days(message)?;
        let apps: Option<Vec<String>> = message.get("apps").and_then(Value::as_array).map(|ids| {
            let ids = ids.iter().filter_map(Value::as_str);
            ids.map(str::to_owned).collect()
        });
        let words = Words::new(text("words").unwrap_or_default());
        let mut left = list.found(|app| {
            apps.as_ref()
                .is_none_or(|ids| ids.iter().any(|id| id == app))
        });
        left.retain(|one| {
            let day = stamp(one.updated);
            let day = day.get(..10).unwrap_or_default();
            from.as_deref().is_none_or(|from| day >= from)
                && to.as_deref().is_none_or(|to| day <= to)
        });
        Ok(Self {
            total: left.len(),
            left: left.into(),
            title: part("title"),
            project: part("project"),
            folders: message["folders"] == true,
            look: list.look(lines(&words)?),
            words,
            rows: Vec::new(),
            found: 0,
            reached: None,
            told: Instant::now(),
        })
    }

    /// Looks at the next chat.
    pub(crate) fn step(&mut self, list: &mut List) -> Step {
        if let Some(one) = self.left.pop_front() {
            self.reached = Some(one.updated);
            if let Some(row) = self.matches(&one, list) {
                self.rows.push(row);
                self.found += 1;
            }
        }
        let more = self.found >= MOST && !self.left.is_empty();
        let done = more || self.left.is_empty();
        if !done && self.rows.len() < MANY && self.told.elapsed() < OFTEN {
            return Step { says: None, done };
        }
        self.told = Instant::now();
        let says = json!({
            "rows": std::mem::take(&mut self.rows),
            "looked": self.total - self.left.len(),
            "total": self.total,
            "reached": self.reached.map(stamp),
            "reached_at": self.reached,
            "today": stamp(chrono::Utc::now().timestamp_millis()).get(..10),
            "more": more,
            "done": done,
        });
        Step {
            says: Some(says),
            done,
        }
    }

    fn matches(&self, one: &Found, list: &mut List) -> Option<Value> {
        let row = list.row(one)?;
        let has = |text: &str, part: &str| part.is_empty() || text.to_lowercase().contains(part);
        if !has(&row.chat.title, &self.title) || !has(&row.project, &self.project) {
            return None;
        }
        let mut shown = shown(&row);
        if self.folders {
            let repo = list.repo(one, &row.chat.cwd);
            shown["cwd"] = json!(row.chat.cwd);
            shown["repo"] = json!(repo.key);
            shown["repo_name"] = json!(repo.name);
        }
        if self.words.is_empty() {
            return Some(shown);
        }
        // The title counts as said: a name the agent gave says what it is on.
        let mut heard = self.words.within(&row.chat.title);
        let mut around = None;
        let all = |heard: &[bool]| heard.iter().all(|is| *is);
        apps::said(one, &self.look, &mut |_, text| {
            let here = self.words.within(text);
            if around.is_none() && here.contains(&true) {
                around = self.words.around(text);
            }
            for (heard, here) in heard.iter_mut().zip(here) {
                *heard |= here;
            }
            around.is_none() || !all(&heard)
        });
        if !all(&heard) {
            return None;
        }
        if let Some([before, found, after]) = around {
            shown["before"] = json!(before);
            shown["found"] = json!(found);
            shown["after"] = json!(after);
        }
        Some(shown)
    }
}

/// `count`: how many messages some chats have, by `<app>:<session>`, told as
/// they are counted.
pub(crate) struct Count {
    left: VecDeque<String>,
    look: Look,
    counts: Map<String, Value>,
    told: Instant,
}

impl Count {
    pub(crate) fn new(message: &Value, list: &List) -> Self {
        let mut count = Self {
            left: VecDeque::new(),
            look: list.look(None),
            counts: Map::new(),
            told: Instant::now(),
        };
        count.add(message);
        count
    }

    /// Counts those of `message` too, before the ones still left: they are
    /// what is in sight now.
    pub(crate) fn add(&mut self, message: &Value) {
        let names = message["count"].as_array().into_iter().flatten();
        let names: Vec<&str> = names.filter_map(Value::as_str).take(MANY).collect();
        for name in names.into_iter().rev() {
            if !self.left.iter().any(|left| left == name) {
                self.left.push_front(name.to_owned());
            }
        }
        // As many as a window can hold.
        self.left.truncate(MOST);
    }

    pub(crate) fn step(&mut self, list: &mut List) -> Step {
        if let Some(name) = self.left.pop_front()
            && let Some((app, session)) = name.split_once(':')
            && let Some(count) = list.count(app, session, &self.look)
        {
            self.counts.insert(name, json!(count));
        }
        let done = self.left.is_empty();
        if !done && (self.counts.is_empty() || self.told.elapsed() < OFTEN) {
            return Step { says: None, done };
        }
        self.told = Instant::now();
        let counts = std::mem::take(&mut self.counts);
        Step {
            says: Some(json!({ "counts": counts, "done": done })),
            done,
        }
    }
}

/// A row of `find`.
fn shown(row: &Row) -> Value {
    let mut shown = json!({
        "app": row.app.id(), "name": row.app.name(), "session": row.chat.session,
        "project": row.project, "title": row.chat.title,
        "updated": row.updated, "at": stamp(row.updated),
    });
    if row.gone {
        shown["gone"] = json!(true);
    }
    if let Some(host) = &row.host {
        shown["host"] = json!(host.name);
        shown["computer"] = json!(host.key);
    }
    if let Some(count) = row.count {
        shown["messages"] = json!(count);
    }
    shown
}

/// All that was said in the chat `one`, as far as it is shown.
pub(crate) fn said(one: &Found, look: &Look) -> Vec<Said> {
    let mut said: Vec<Said> = Vec::new();
    let mut letters = 0;
    apps::said(one, look, &mut |user, text| {
        letters += text.len();
        said.push(Said {
            user,
            text: text.to_owned(),
        });
        said.len() < LONGEST && letters < LETTERS
    });
    said
}

/// Tells the lines of a log with any of `words` from the rest, unparsed. A
/// word is there as JSON has it.
fn lines(words: &Words) -> Result<Option<regex::bytes::Regex>, String> {
    if words.is_empty() {
        return Ok(None);
    }
    let words = words.each().map(|word| {
        let word = Value::String(word).to_string();
        regex::escape(&word[1..word.len() - 1])
    });
    let any = words.collect::<Vec<_>>().join("|");
    RegexBuilder::new(&any)
        .case_insensitive(true)
        .build()
        .map(Some)
        .map_err(|_| "these words are too long to look for".to_owned())
}

/// The first and last day `message` asks for, as dates: `days` back from
/// today, or `from` and `to`.
fn days(message: &Value) -> Result<(Option<String>, Option<String>), String> {
    if let Some(days) = message.get("days").and_then(Value::as_f64) {
        let days = (days.max(1.0) as u64).min(36_500);
        let first = Local::now()
            .date_naive()
            .checked_sub_days(Days::new(days - 1));
        return Ok((first.map(|day| day.to_string()), None));
    }
    let date = |key: &str| match message.get(key).and_then(Value::as_str) {
        None => Ok(None),
        Some(date) => date
            .parse::<chrono::NaiveDate>()
            .map(|date| Some(date.to_string()))
            .map_err(|_| format!("`{key}` is a date, such as \"2026-03-14\"")),
    };
    Ok((date("from")?, date("to")?))
}

/// `updated` as a date and time here that sort as text.
fn stamp(updated: i64) -> String {
    DateTime::from_timestamp_millis(updated).map_or_else(String::new, |at| {
        let at = at.with_timezone(&Local);
        at.format("%Y-%m-%dT%H:%M:%S").to_string()
    })
}
