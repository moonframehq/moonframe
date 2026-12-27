//! `gather`: what the user typed in their chats that sounds like how they want
//! things, for an agent to learn from. Told apart here, by words alone, so
//! that the rest of a year's chats need go nowhere.

use {
    crate::{
        apps::{self, Found, Look},
        find::Step,
        list::List,
    },
    moonframe_providers::said::Said,
    regex::{Regex, RegexBuilder, bytes},
    serde_json::{Value, json},
    std::{
        collections::{HashSet, VecDeque},
        time::{Duration, Instant},
    },
};

const DAY: i64 = 24 * 60 * 60 * 1000;
/// What is found is told this often.
const OFTEN: Duration = Duration::from_millis(250);
/// The longest message taken for typed, in bytes: what is longer was pasted.
const TYPED: usize = 1500;
/// How long a sentence may be, in bytes, and how many one chat gives.
const SENTENCE: std::ops::RangeInclusive<usize> = 8..=280;
const EACH: usize = 12;
/// Sentences longer than this that come again word for word are a template's.
const TEMPLATE: usize = 80;
/// The most chats told at once: a message may hold only so many values.
const MANY: usize = 200;
/// The most one gather brings, in bytes, whatever is asked.
const MOST: u64 = 2 << 20;

/// How people say what they want of an agent, in a few languages.
const WANTS: &str = r"\b(always|never|don[’']?t|do not|stop|prefer|rather than|instead of|i (like|want|hate|love|use|dislike)|we (use|want|like)|please (use|keep|avoid|write)|shorter|simpler|too (long|short|verbose|complex|many|much)|from now on|every time|each time|make sure|avoid|keep (it|them|the)|remember|toujours|jamais|je (pr[ée]f[èe]re|veux|n[’']aime)|[ée]vite|plut[ôo]t|siempre|nunca|prefiero|evita|immer|niemals|bevorzuge|lieber|sempre|preferisco|prefiro)\b";
/// Of each of those, letters a log always holds as they are: a line with none
/// is not parsed.
const HINTS: &str = r"always|never|don|do not|stop|prefer|rather|instead|i (like|want|hate|love|use|dislike)|we (use|want|like)|please|shorter|simpler|too |from now|every time|each time|make sure|avoid|keep|remember|toujours|jamais|je |vite|plut|siempre|nunca|prefiero|evita|immer|niemals|bevorzuge|lieber|sempre|preferisco|prefiro";
/// How a key or a password looks, or what it is called. A line with one, and the
/// next, are left out whatever they say of it. A best effort.
const SECRETS: &str = r"-----begin|aiza|akia|eyjhbg|gh[opsu]_|github_pat_|glpat-|\bsk[-_]\w|xox[abprs]-|bearer\s|://|passw|passphrase|passcode|passkey|credential|secret|token|api[_ -]?key|private key|contrase|mot de passe|kennwort|senha|[a-z0-9+/_-]{32,}";

pub(crate) struct Gather {
    left: VecDeque<Found>,
    total: usize,
    projects: HashSet<String>,
    /// The chats looked at before.
    skip: HashSet<String>,
    look: Look,
    wants: Regex,
    secrets: Regex,
    /// The long sentences found.
    templates: HashSet<String>,
    chats: Vec<Value>,
    /// The chats of those projects so far.
    within: usize,
    size: u64,
    most: u64,
    now: i64,
    /// It is not time yet.
    early: bool,
    told: Instant,
}

fn any(pattern: &str) -> Result<Regex, String> {
    let built = RegexBuilder::new(pattern).case_insensitive(true).build();
    built.map_err(|error| error.to_string())
}

impl Gather {
    pub(crate) fn new(message: &Value, list: &List) -> Result<Self, String> {
        let names = |key: &str| -> HashSet<String> {
            let names = message["gather"][key].as_array().into_iter().flatten();
            names.filter_map(Value::as_str).map(str::to_owned).collect()
        };
        let skip = message["skip"].as_array().into_iter().flatten();
        let skip = skip.filter_map(Value::as_str).map(str::to_owned).collect();
        let number = |key: &str| message.get(key).and_then(Value::as_f64).map(|at| at as i64);
        let now = chrono::Utc::now().timestamp_millis();
        let after = number("days")
            .map(|days| now - days.clamp(1, 36_500) * DAY)
            .max(number("after"))
            .ok_or("say how far back: `days`, or `after`")?;
        let before = number("before").unwrap_or(i64::MAX);
        let early = number("every").is_some_and(|days| now - after < days * DAY);
        let wanted = names("apps");
        let mut left = if early {
            Vec::new()
        } else {
            list.found(|app| wanted.contains(app))
        };
        left.retain(|one| one.updated > after && one.updated < before);
        let hints = bytes::RegexBuilder::new(HINTS)
            .case_insensitive(true)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            total: left.len(),
            left: left.into(),
            projects: names("projects"),
            skip,
            look: list.look(Some(hints)),
            wants: any(WANTS)?,
            secrets: any(SECRETS)?,
            templates: HashSet::new(),
            chats: Vec::new(),
            within: 0,
            size: 0,
            most: number("most").map_or(MOST, |most| most.unsigned_abs().min(MOST)),
            now,
            early,
            told: Instant::now(),
        })
    }

    /// Looks at the next chat.
    pub(crate) fn step(&mut self, list: &mut List) -> Step {
        if let Some(one) = self.left.pop_front()
            && let Some(row) = list.row(&one)
        {
            let id = match &one.host {
                None => format!("{}:{}", one.app.id(), row.chat.session),
                Some(host) => format!("{}@{}:{}", one.app.id(), host.key, row.chat.session),
            };
            let repo = list.repo(&one, &row.chat.cwd);
            if self.projects.contains(&repo.key) && !self.skip.contains(&id) {
                self.within += 1;
                let lines = self.lines(&one);
                if !lines.is_empty() {
                    self.chats.push(json!({
                        "id": id,
                        "project": repo.name, "updated": one.updated, "lines": lines,
                    }));
                }
            }
        }
        let full = self.size >= self.most;
        let done = full || self.left.is_empty();
        if !done && self.chats.len() < MANY && self.told.elapsed() < OFTEN {
            return Step { says: None, done };
        }
        self.told = Instant::now();
        let says = json!({
            "chats": std::mem::take(&mut self.chats),
            "looked": self.total - self.left.len(),
            "total": self.total,
            "within": self.within,
            "now": self.now,
            "early": self.early,
            "full": full,
            "done": done,
        });
        Step {
            says: Some(says),
            done,
        }
    }

    fn lines(&mut self, one: &Found) -> Vec<String> {
        let mut said: Vec<Said> = Vec::new();
        apps::said(one, &self.look, &mut |user, text| {
            if user && text.len() <= TYPED {
                said.push(Said {
                    user,
                    text: text.to_owned(),
                });
            }
            true
        });
        let mut lines: Vec<String> = Vec::new();
        // The last ones are how the user wants it by then.
        for text in said.iter().rev().map(|one| one.text.as_str()) {
            for sentence in self.sentences(text) {
                if lines.len() == EACH {
                    return lines;
                }
                let again = sentence.len() > TEMPLATE && !self.templates.insert(sentence.clone());
                if !again && !lines.contains(&sentence) {
                    self.size += sentence.len() as u64;
                    lines.push(sentence);
                }
            }
        }
        lines
    }

    /// The sentences of `text` that say what the user wants, each on one line.
    fn sentences(&self, text: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut code = false;
        let mut after = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with("```") {
                code = !code;
                continue;
            }
            // Quoted, a table, or a log's.
            if code || line.starts_with(['>', '|', '<', '{', '$']) {
                continue;
            }
            if line.is_empty() {
                continue;
            }
            // A line that names a secret may tell it in the next.
            let hidden = self.secrets.is_match(line);
            if std::mem::replace(&mut after, hidden) || hidden {
                continue;
            }
            for sentence in line.split_inclusive(['.', '!', '?', ';']) {
                let sentence: Vec<&str> = sentence.split_whitespace().collect();
                let sentence = sentence.join(" ").replace(['<', '>', '|'], " ");
                if SENTENCE.contains(&sentence.len()) && self.wants.is_match(&sentence) {
                    found.push(sentence);
                }
            }
        }
        found
    }
}
