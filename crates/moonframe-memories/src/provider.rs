//! The provider: shares the memories as `app.memories`, takes the user's
//! changes from the mods its settings name, and answers agents' tools on a
//! socket only the user can open. Nothing polls.
//!
//! `app.memories` is `{ available, error?, tools, count, list = { {
//! id, text, every, pinned, agent?, window?, time } } }`: the pinned first,
//! then the newest. Messages, each answered `{ reply = id or the action,
//! action, ok, error? }`, only from the mods in `[settings] managers`:
//! - `{ add = { text, every?, pinned? } }` (with `memory`, its id)
//! - `{ change = "<id>", text?, every?, pinned? }`
//! - `{ forget = "<id>" }`, `{ restore = "<id>" }`: for 30 days.
//! - `{ search = "<words>" }` (with `found`, ids, the best first)
//! - `{ look = true }`: shares them again, as another app may have changed them.

use {
    crate::{
        brief::brief,
        mcp::Asker,
        store::{Change, Memory, New, Store},
    },
    moonframe_core::Data,
    moonframe_packages::paths,
    moonframe_providers::{
        Handle, Mods, Native, from_json,
        mcp::socket::{self, Listening},
        owner, to_json,
    },
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        time::{SystemTime, UNIX_EPOCH},
    },
};

/// Memories shared: every mod that reads them takes them in on the window's
/// thread. A search finds the others, for an agent.
const SHARED: usize = 300;
/// Memories an agent's search finds.
const FOUND: usize = 12;

/// Where agents' tools ask, and the socket behind it, while a provider
/// listens.
static SOCKET: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);

/// What a new chat's agent is told, while a provider has it.
static BRIEF: Mutex<Option<String>> = Mutex::new(None);

/// What the agent of a new chat is told before its first prompt: how to use
/// the tools, and what the user pinned.
pub fn words() -> Option<String> {
    BRIEF.lock().ok()?.clone()
}

/// Where `moonframe mcp memories` asks, while an app here has the provider.
pub fn socket() -> Option<PathBuf> {
    SOCKET.lock().ok()?.as_ref().map(|(path, _)| path.clone())
}

pub fn native() -> Box<dyn Native> {
    Box::new(Memories::new(file()))
}

/// One file for all of the user's apps, whatever each is named, so what is
/// for every app is.
fn file() -> PathBuf {
    paths::state_dir()
        .with_file_name("moonframe")
        .join("memories.sqlite")
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs().cast_signed())
}

/// The memories, and where they are shared: the provider's thread and the
/// agents' both change them, and share what they changed before the next.
struct Shelf {
    store: Store,
    host: Handle,
    tools: bool,
}

struct Memories {
    file: PathBuf,
    managers: Mods,
    shelf: Option<Arc<Mutex<Shelf>>>,
    problem: Option<String>,
    listening: Option<Listening>,
}

impl Memories {
    fn new(file: PathBuf) -> Self {
        Self {
            file,
            managers: Mods::default(),
            shelf: None,
            problem: None,
            listening: None,
        }
    }

    fn open(&mut self, host: &Handle, at: &Path) -> Result<(), String> {
        let store = Store::open(&self.file, &app(host))?;
        store.sweep(now())?;
        let shelf = Arc::new(Mutex::new(Shelf {
            store,
            host: host.clone(),
            tools: false,
        }));
        let asked = Arc::clone(&shelf);
        // Without the tools, the user's own memories still work.
        match socket::serve(at, "memories", move |line| {
            answer(&mut lock(&asked), line).to_string()
        }) {
            Ok(listening) => {
                if let Ok(mut socket) = SOCKET.lock() {
                    *socket = Some((listening.path().to_owned(), listening.own().to_owned()));
                }
                self.listening = Some(listening);
                lock(&shelf).tools = true;
            },
            Err(error) => tracing::info!("memories: no tools for agents: {error}"),
        }
        lock(&shelf).share()?;
        self.shelf = Some(shelf);
        Ok(())
    }
}

impl Drop for Memories {
    fn drop(&mut self) {
        if let Some(listening) = &self.listening
            && let Ok(mut socket) = SOCKET.lock()
            && socket
                .as_ref()
                .is_some_and(|(_, own)| own == listening.own())
        {
            *socket = None;
            if let Ok(mut words) = BRIEF.lock() {
                *words = None;
            }
        }
    }
}

/// The app they are for: its profile's name, or its own.
fn app(host: &Handle) -> String {
    let named = host.settings().get("app").and_then(Data::as_str);
    named.map_or_else(
        || {
            moonframe_providers::profile()
                .unwrap_or(paths::name())
                .to_owned()
        },
        str::to_owned,
    )
}

/// This app's, the same at every launch, as chats outlive the app.
fn address(host: &Handle) -> PathBuf {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    host.dir().hash(&mut hasher);
    socket::address(&format!("memories-{:016x}.sock", hasher.finish()))
}

fn lock(shelf: &Mutex<Shelf>) -> MutexGuard<'_, Shelf> {
    shelf.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shelf {
    fn share(&self) -> Result<(), String> {
        let list = self.store.list(SHARED)?;
        if let Ok(mut words) = BRIEF.lock() {
            *words = brief(&list, self.tools);
        }
        let shown: Vec<Value> = list.iter().map(shown).collect();
        self.host.publish_json(&json!({
            "available": true,
            "tools": self.tools,
            "count": self.store.count()?,
            "list": shown,
        }));
        Ok(())
    }

    /// What a mod asks: the fields of its answer.
    fn act(&mut self, action: &str, message: &Value) -> Result<Value, String> {
        let asked = &message[action];
        let store = &mut self.store;
        let answer = match action {
            "add" => {
                let new = New {
                    text: asked["text"].as_str().unwrap_or_default(),
                    every: asked["every"] == true,
                    pinned: asked["pinned"] == true,
                    ..New::default()
                };
                let (id, _) = store.add(new, now())?;
                json!({ "memory": id.to_string() })
            },
            "change" => {
                let change = Change {
                    text: message["text"].as_str(),
                    every: message["every"].as_bool(),
                    pinned: message["pinned"].as_bool(),
                };
                store.change(number(asked)?, change, now())?;
                json!({})
            },
            "forget" => {
                store.forget(number(asked)?, now())?;
                json!({})
            },
            "restore" => {
                store.restore(number(asked)?)?;
                json!({})
            },
            "search" => {
                let found = store.search(asked.as_str().unwrap_or_default(), SHARED)?;
                let ids: Vec<String> = found.iter().map(|found| found.id.to_string()).collect();
                return Ok(json!({ "found": ids, "search": asked }));
            },
            _ => json!({}),
        };
        self.share()?;
        Ok(answer)
    }

    /// What an agent's `tool` says. Its last line names the memories it is
    /// about, for the chat to draw them (`use "memory-lines"`).
    fn tool(&mut self, tool: &str, arguments: &Value, asker: &Asker) -> Result<String, String> {
        let text = arguments["text"].as_str().unwrap_or_default();
        let given = |name: &'static str| {
            arguments[name]
                .as_i64()
                .or_else(|| arguments[name].as_str()?.parse().ok())
                .ok_or("give the number memory_search shows, as `id`")
        };
        let own = |store: &Store, id: i64| {
            match store.get(id)?.pinned {
            true => Err(
                "The user pinned that one, so only they change it: ask them to, under the brain button"
                    .to_owned(),
            ),
            false => Ok(()),
        }
        };
        let store = &mut self.store;
        let said = match tool {
            "memory_search" => {
                let query = arguments["query"].as_str().unwrap_or_default();
                let found = store.search(query, FOUND)?;
                if found.is_empty() {
                    return Ok("Nothing remembered about that.".to_owned());
                }
                let lines: Vec<String> = found
                    .iter()
                    .map(|memory| format!("{}: \"{}\"", memory.id, memory.text))
                    .collect();
                let ids: Vec<i64> = found.iter().map(|memory| memory.id).collect();
                return Ok(format!(
                    "The user's notes, quoted:\n{}\n{}",
                    lines.join("\n"),
                    named(&ids)
                ));
            },
            "memory_add" => {
                let new = New {
                    text,
                    every: arguments["every_app"] == true,
                    pinned: false,
                    writer: Some(asker.agent.as_str())
                        .filter(|name| !name.is_empty())
                        .or(Some("agent")),
                    source: Some(asker.window.as_str()).filter(|name| !name.is_empty()),
                };
                let (id, fresh) = store.add(new, now())?;
                if !fresh {
                    return Ok(format!("Remembered already, as {id}.\n{}", named(&[id])));
                }
                format!("Remembered, as {id}.\n{}", named(&[id]))
            },
            "memory_update" => {
                let id = given("id")?;
                own(store, id)?;
                let change = Change {
                    text: Some(text),
                    ..Change::default()
                };
                store.change(id, change, now())?;
                format!("Corrected {id}.\n{}", named(&[id]))
            },
            "memory_forget" => {
                let id = given("id")?;
                own(store, id)?;
                store.forget(id, now())?;
                format!("Forgot {id}.\n{}", named(&[id]))
            },
            other => return Err(format!("no tool `{other}`")),
        };
        self.share()?;
        Ok(said)
    }
}

/// The line that names memories to the chat.
fn named(ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    format!("[memories {}]", ids.join(" "))
}

fn shown(memory: &Memory) -> Value {
    json!({
        "id": memory.id.to_string(),
        "text": memory.text,
        "every": memory.app.is_none(),
        "pinned": memory.pinned,
        "agent": memory.writer,
        "window": memory.source,
        "time": memory.updated,
    })
}

/// Answers a line of [`crate::mcp::ask`]'s.
fn answer(shelf: &mut Shelf, line: &str) -> Value {
    let asked: Value = serde_json::from_str(line).unwrap_or_default();
    let named = |key: &str| asked[key].as_str().unwrap_or_default().to_owned();
    let asker = Asker {
        agent: named("agent"),
        window: named("window"),
    };
    match shelf.tool(&named("tool"), &asked["arguments"], &asker) {
        Ok(text) => json!({ "text": text }),
        Err(error) => json!({ "error": error }),
    }
}

/// An id as it was shared.
fn number(id: &Value) -> Result<i64, String> {
    id.as_str()
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| "not a memory's id".to_owned())
}

/// What a mod may ask.
const ACTIONS: &[&str] = &[
    // keep-sorted start
    "add", "change", "forget", "look", "restore", "search",
    // keep-sorted end
];

impl Native for Memories {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.managers = Mods::from_settings(host.settings(), "managers");
        if let Err(problem) = self.open(host, &address(host)) {
            host.publish_json(&json!({
                "available": false, "error": problem, "tools": false, "count": 0, "list": [],
            }));
            self.problem = Some(problem);
        }
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        // The host's own news, such as which project a terminal is in, is
        // no action.
        let Some(action) = ACTIONS
            .iter()
            .copied()
            .find(|key| message.get(*key).is_some())
        else {
            return;
        };
        let done = if !self.managers.allows(from) {
            let owner = owner(from);
            Err(format!(
                "`{owner}` may not use the memories: add it to `managers` in providers/memories"
            ))
        } else if let Some(shelf) = &self.shelf {
            lock(shelf).act(action, &message)
        } else {
            Err(self.problem.clone().unwrap_or_default())
        };
        let id = message.get("id").filter(|id| !id.is_null());
        let mut reply = json!({
            "reply": id.cloned().unwrap_or_else(|| action.into()),
            "action": action,
            "ok": done.is_ok(),
        });
        match done {
            Ok(Value::Object(fields)) => {
                for (key, value) in fields {
                    reply[key] = value;
                }
            },
            Ok(_) => {},
            Err(error) => reply["error"] = error.into(),
        }
        match from_json(&reply) {
            Ok(reply) => host.send(from, reply),
            Err(error) => tracing::warn!("cannot answer {from}: {error}"),
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
