//! The chats found, newest first, read only as far as a question needs.

use {
    crate::{
        LIMIT, MOST,
        apps::{self, App, Chat, Found, Root},
    },
    chrono::{DateTime, Local, Utc},
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        path::{Component, Path},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// The chats a search opens, the newest ones, for each `depth` asked.
const SEARCHED: usize = 1500;

pub(crate) struct Ask {
    app: Option<String>,
    search: String,
    limit: usize,
    /// The most chats a search opens.
    searched: usize,
}

impl Ask {
    pub(crate) fn read(message: &Value) -> Self {
        let text = |key: &str| message.get(key).and_then(Value::as_str);
        let limit = message.get("limit").and_then(Value::as_u64);
        let depth = message.get("depth").and_then(Value::as_u64);
        let depth = depth.map_or(1, |depth| {
            usize::try_from(depth).unwrap_or(usize::MAX).max(1)
        });
        Self {
            app: text("app").map(str::to_owned),
            search: text("search").unwrap_or_default().trim().to_lowercase(),
            limit: limit.map_or(LIMIT, |limit| {
                usize::try_from(limit).unwrap_or(MOST).clamp(1, MOST)
            }),
            searched: depth.saturating_mul(SEARCHED),
        }
    }
}

#[cfg(test)]
impl Ask {
    pub(crate) fn search_at_most(&mut self, chats: usize) {
        self.searched = chats;
    }

    pub(crate) fn searched(&self) -> usize {
        self.searched
    }
}

pub(crate) struct List {
    roots: Vec<Root>,
    /// What each chat's file said when it was last changed at the time given.
    read: HashMap<(App, String), (i64, Option<Chat>)>,
    stopped: Arc<AtomicBool>,
}

impl List {
    pub(crate) fn new(roots: Vec<Root>, stopped: Arc<AtomicBool>) -> Self {
        Self {
            roots,
            read: HashMap::new(),
            stopped,
        }
    }

    /// The agents that have chats here, without opening one.
    pub(crate) fn apps(&self) -> Vec<Value> {
        self.roots
            .iter()
            .filter(|root| apps::any(root))
            .map(|root| json!({ "id": root.app.id(), "name": root.app.name() }))
            .collect()
    }

    /// `{ rows, more, older }`, or nothing once stopped.
    pub(crate) fn answer(&mut self, ask: &Ask) -> Option<Value> {
        let mut found: Vec<Found> = Vec::new();
        for root in &self.roots {
            if ask.app.as_deref().is_none_or(|app| app == root.app.id()) {
                found.extend(apps::find(root));
            }
            if self.stopped.load(Ordering::Relaxed) {
                return None;
            }
        }
        found.sort_by_key(|one| std::cmp::Reverse(one.updated));
        let now = Utc::now().timestamp_millis();
        let (mut rows, mut more, mut older) = (Vec::new(), false, false);
        for (opened, one) in found.iter().enumerate() {
            if self.stopped.load(Ordering::Relaxed) {
                return None;
            }
            if !ask.search.is_empty() && opened >= ask.searched {
                older = true;
                break;
            }
            let Some(chat) = self.chat(one) else {
                continue;
            };
            let project = project(&chat.cwd);
            if !(chat.title.to_lowercase().contains(&ask.search)
                || project.to_lowercase().contains(&ask.search))
            {
                continue;
            }
            // One past the limit tells that there are more.
            if rows.len() == ask.limit {
                more = true;
                break;
            }
            let mut row = json!({
                "app": one.app.id(), "name": one.app.name(), "session": chat.session,
                "cwd": chat.cwd, "project": project, "title": chat.title,
                "updated": one.updated, "age": age(one.updated, now),
            });
            if let Some(reply) = &chat.reply {
                row["reply"] = json!(reply);
            }
            if !Path::new(&chat.cwd).is_dir() {
                row["gone"] = json!(true);
            }
            rows.push(row);
        }
        Some(json!({ "rows": rows, "more": more, "older": older }))
    }

    fn chat(&mut self, one: &Found) -> Option<Chat> {
        let key = (one.app, one.key.clone());
        if let Some((updated, chat)) = self.read.get(&key)
            && *updated == one.updated
        {
            return chat.clone();
        }
        let chat = apps::read(one).filter(|chat| !own(&chat.cwd));
        self.read.insert(key, (one.updated, chat.clone()));
        chat
    }
}

/// The folder's name.
fn project(cwd: &str) -> String {
    Path::new(cwd).file_name().map_or_else(
        || cwd.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Whether a chat in `cwd` is one of an app's on Moonframe, which lists it
/// itself: those work in `moonframe/profiles/<app>/` in the user's settings.
fn own(cwd: &str) -> bool {
    let parts: Vec<_> = Path::new(cwd)
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    parts
        .windows(2)
        .any(|pair| matches!(pair, ["moonframe", "profiles"]))
}

/// How long ago `updated` was, as a list says it.
fn age(updated: i64, now: i64) -> String {
    let minutes = (now - updated).max(0) / 60_000;
    match minutes {
        0 => "now".to_owned(),
        1..60 => format!("{minutes} min"),
        60..1440 => format!("{} h", minutes / 60),
        1440..10_080 => match minutes / 1440 {
            1 => "1 day".to_owned(),
            days => format!("{days} days"),
        },
        _ => DateTime::from_timestamp_millis(updated).map_or_else(String::new, |at| {
            let at = at.with_timezone(&Local);
            let year = DateTime::from_timestamp_millis(now)
                .map(|now| now.with_timezone(&Local).format("%Y").to_string());
            if year == Some(at.format("%Y").to_string()) {
                at.format("%b %-d").to_string()
            } else {
                at.format("%b %Y").to_string()
            }
        }),
    }
}
