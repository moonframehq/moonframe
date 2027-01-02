//! The chats found, newest first, read only as far as a question needs.

use {
    crate::{
        LIMIT, MOST,
        apps::{self, App, Chat, Found, Id, Look, Root},
        elsewhere::Host,
        find,
        repo::{self, Repo},
    },
    chrono::{DateTime, Local, Utc},
    moonframe_providers::said::{self, Words},
    regex::bytes::Regex,
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        path::{Component, Path, PathBuf},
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
    home: PathBuf,
    roots: Vec<Root>,
    /// Those of the chats copied from other computers.
    copied: Vec<Root>,
    /// The project of each folder looked up.
    repos: HashMap<String, Repo>,
    /// What each chat's file said when it was last changed at the time given.
    read: HashMap<Id, (i64, Option<Chat>)>,
    /// How many messages each has, counted when it was last changed then.
    counts: HashMap<Id, (i64, usize)>,
    stopped: Arc<AtomicBool>,
}

/// A chat as a row shows it.
pub(crate) struct Row {
    pub(crate) app: App,
    pub(crate) chat: Chat,
    pub(crate) project: String,
    pub(crate) updated: i64,
    /// Its folder went away.
    pub(crate) gone: bool,
    /// The computer it was had on, if that is another.
    pub(crate) host: Option<Arc<Host>>,
    /// How many messages it has, where that was counted.
    pub(crate) count: Option<usize>,
}

impl List {
    pub(super) fn watch(
        &self,
        inbox: std::sync::mpsc::Sender<crate::Heard>,
    ) -> Option<notify::RecommendedWatcher> {
        crate::watch::start(&self.roots, inbox)
    }

    pub(crate) fn new(home: &Path, stopped: Arc<AtomicBool>) -> Self {
        Self {
            home: home.to_owned(),
            roots: apps::roots(home),
            copied: Vec::new(),
            repos: HashMap::new(),
            read: HashMap::new(),
            counts: HashMap::new(),
            stopped,
        }
    }

    /// Takes `roots` for where the chats of other computers are now.
    pub(crate) fn copy(&mut self, roots: Vec<Root>) {
        self.copied = roots;
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    pub(crate) fn look(&self, lines: Option<Regex>) -> Look {
        Look {
            lines,
            stopped: Arc::clone(&self.stopped),
        }
    }

    /// The chats of the agents `wanted` takes, newest first, unopened.
    pub(crate) fn found(&self, wanted: impl Fn(&str) -> bool) -> Vec<Found> {
        let roots = self.roots.iter().chain(&self.copied);
        let roots = roots.filter(|root| wanted(root.app.id()));
        let mut found: Vec<Found> = roots.flat_map(apps::find).collect();
        found.sort_by_key(|one| std::cmp::Reverse(one.updated));
        found
    }

    /// The project of the chat `one`, had in `cwd`.
    pub(crate) fn repo(&mut self, one: &Found, cwd: &str) -> Repo {
        if let Some(host) = &one.host {
            return repo::there(cwd, host);
        }
        if let Some(repo) = self.repos.get(cwd) {
            return repo.clone();
        }
        let repo = repo::of(cwd, &self.home);
        self.repos.insert(cwd.to_owned(), repo.clone());
        repo
    }

    pub(crate) fn row(&mut self, one: &Found) -> Option<Row> {
        let chat = self.chat(one)?;
        let counted = self.counts.get(&one.id());
        Some(Row {
            app: one.app,
            project: project(&chat.cwd),
            updated: one.updated,
            gone: one.host.is_none() && !Path::new(&chat.cwd).is_dir(),
            host: one.host.clone(),
            count: counted
                .filter(|(at, _)| *at == one.updated)
                .map(|(_, count)| *count),
            chat,
        })
    }

    /// The chat `session` of the agent `app`, if it is one a list shows.
    /// `app` is `<agent>@<computer>` for one copied from another.
    pub(crate) fn one(&mut self, app: &str, session: &str) -> Option<(Found, Chat)> {
        let (app, computer) = app
            .split_once('@')
            .map_or((app, None), |(app, computer)| (app, Some(computer)));
        let mut found = self.found(|id| id == app);
        found.retain(|one| one.host.as_ref().map(|host| host.key.as_str()) == computer);
        // Most say in their file's name whose they are: those are opened first.
        found.sort_by_key(|one| !one.key.contains(session));
        found.into_iter().find_map(|one| {
            let chat = self.chat(&one).filter(|chat| chat.session == session)?;
            Some((one, chat))
        })
    }

    pub(crate) fn count(&mut self, app: &str, session: &str, look: &Look) -> Option<usize> {
        let (one, _) = self.one(app, session)?;
        let key = one.id();
        if let Some((updated, count)) = self.counts.get(&key)
            && *updated == one.updated
        {
            return Some(*count);
        }
        let mut count = 0;
        apps::said(&one, look, &mut |_, _| {
            count += 1;
            true
        });
        // One left in the middle, as the app closes, has no count.
        (!self.stopped()).then(|| {
            self.counts.insert(key, (one.updated, count));
            count
        })
    }

    /// A page of what was said in a chat, for `{ read = { app, session },
    /// words?, at? }`.
    pub(crate) fn read(&mut self, message: &Value) -> Result<Value, String> {
        let text = |key: &str| message["read"][key].as_str().unwrap_or_default();
        let app = match text("computer") {
            "" => text("app").to_owned(),
            computer => format!("{}@{computer}", text("app")),
        };
        let (one, _) = self
            .one(&app, text("session"))
            .ok_or("This chat is no longer there.")?;
        let said = find::said(&one, &self.look(None));
        let at = message.get("at").and_then(Value::as_f64);
        let words = Words::new(message["words"].as_str().unwrap_or_default());
        Ok(said::page(&said, &words, at.map(|at| at.max(0.0) as usize)))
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
        let key = one.id();
        if let Some((updated, chat)) = self.read.get(&key)
            && *updated == one.updated
        {
            return chat.clone();
        }
        let chat = shown(one);
        self.read.insert(key, (one.updated, chat.clone()));
        chat
    }
}

/// The chat `one`, unless no list shows it.
pub(crate) fn shown(one: &Found) -> Option<Chat> {
    apps::read(one).filter(|chat| !own(&chat.cwd))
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
pub(crate) fn own(cwd: &str) -> bool {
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
pub(crate) fn age(updated: i64, now: i64) -> String {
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
