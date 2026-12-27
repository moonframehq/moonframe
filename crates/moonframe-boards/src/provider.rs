//! The provider: sends windows the boards they show, takes what the user
//! does on them, and answers agents' tools. Nothing of a board is shared as
//! `app.boards`, which only says whether they work: `{ available, error? }`.
//!
//! The window of a chat sends:
//! - `{ watch = "<board>" }`: it hears `{ board = { id, state = "ready",
//!   title, kind, revision, view, items, removed } }`, then each change: with
//!   `since`, only what is new. `state` is else `asking` (the user is asked
//!   whether this chat may), `refused` or `unavailable`, with `error`. `view`
//!   is this view's number, for ids nobody else makes, and `chat` whose
//!   window it is. What is said about its shapes comes as `threads`, those
//!   that changed, with `all_threads`, the numbers of all there are.
//! - `{ leave = true }`: it shows none any more.
//! - `{ change = { id, seen, ops } }`: what the user did, answered
//!   `{ changed = { id, revision } }` or `{ changed = { id, error } }`.
//! - `{ undo = "<id>" }`, `{ redo = "<id>" }`: of the user's own changes,
//!   answered the same.
//! - `{ note = { id, thread, text?, settle? } }`: what the user says in a
//!   thread, which leaves it to an agent, or with `settle` ends it. It is
//!   answered `{ noted = { id, error? } }`.
//!
//! The shell sends `{ revoke = "window-3" }` when that chat is gone. Mods the
//! settings name in `managers` may show every board, and `{ remove =
//! "<board>" }` one for good.

use {
    crate::{
        access::Access,
        agents::{self, Answering},
        desk::Desk,
        window::{self, Turn, Views},
    },
    moonframe_connections::shared,
    moonframe_core::{Data, agent_mod},
    moonframe_packages::paths,
    moonframe_providers::{Handle, Mods, Native, mcp::socket, native::Origin, to_json},
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::{Arc, atomic::AtomicBool},
        time::Duration,
    },
};

/// The provider's folder.
pub(crate) const NAME: &str = "boards";
/// How long a chat waits for the boards to open as the app starts.
pub(crate) const OPENS: Duration = Duration::from_secs(8);
/// The mod that ends chats.
const SHELL: &str = "shell";
/// Who the user is, to a board.
pub(crate) const YOU: &str = "you";

pub fn native() -> Box<dyn Native> {
    let profile = moonframe_providers::profile();
    let key = profile.unwrap_or(paths::name());
    Box::new(Boards::new(
        // One file for all of the user's apps, whatever each is named, so
        // that two of them can show one board.
        paths::state_dir()
            .with_file_name("moonframe")
            .join("boards.sqlite"),
        paths::state_dir().join(format!("boards-{key}.key")),
        Access::new(
            &app(paths::name(), profile),
            Box::new(|question, over: &Arc<AtomicBool>| shared().ask_unless(question, over)),
        ),
    ))
}

/// Whose chats these are, in the one file: two apps may have profiles of one
/// name, and neither name holds a `/`.
fn app(name: &str, profile: Option<&str>) -> String {
    profile.map_or_else(|| name.to_owned(), |profile| format!("{name}/{profile}"))
}

pub(crate) struct Boards {
    key: PathBuf,
    managers: Mods,
    desk: Arc<Desk>,
    access: Arc<Access>,
    views: Option<Arc<Views>>,
    answering: Option<Arc<Answering>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Heard {
    progress: Option<crate::progress::Shell>,
    change: Option<Did>,
    leave: bool,
    note: Option<Says>,
    redo: Option<String>,
    remove: Option<String>,
    revoke: Option<String>,
    undo: Option<String>,
    watch: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Did {
    id: String,
    #[serde(default)]
    seen: u64,
    ops: Value,
}

/// What the user says in a thread.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Says {
    id: String,
    thread: u64,
    #[serde(default)]
    text: String,
    #[serde(default)]
    settle: bool,
}

impl Boards {
    pub(crate) fn new(file: PathBuf, key: PathBuf, access: Access) -> Self {
        Self {
            key,
            managers: Mods::default(),
            desk: Arc::new(Desk::new(&file)),
            access: Arc::new(access),
            views: None,
            answering: None,
        }
    }

    fn open(&mut self, host: &Handle) -> Result<(), String> {
        self.desk.done(&json!({ "ask": "list", "chat": "" }))?;
        if let Err(error) = self
            .access
            .progress
            .start(&self.key.with_extension("progress.sqlite"), host.clone())
        {
            tracing::warn!("boards: progress unavailable: {error}");
        }
        crate::copied::opened(&self.desk, &self.access);
        self.views = Some(Arc::new(Views::new(host.clone(), Arc::clone(&self.desk))));
        let tools = moonframe_providers::mcp::pass::secret(&self.key).and_then(|secret| {
            let (desk, access) = (Arc::clone(&self.desk), Arc::clone(&self.access));
            agents::listen(&address(host.dir(), &self.key), &secret, desk, access)
        });
        // Without the tools, the user's own hand still works.
        match tools {
            Ok(answering) => self.answering = Some(answering),
            Err(error) => tracing::warn!("boards: no tools for agents: {error}"),
        }
        Ok(())
    }

    /// The chat `from` belongs to, or none for a mod that may use them all.
    fn chat(&self, from: &str) -> Result<Option<String>, String> {
        // Another view of a mod, such as a pane, is `window-3#pane-page`.
        let name = agent_mod(from).split('#').next().unwrap_or(from);
        if self.managers.allows(from) {
            Ok(None)
        } else if window::is_own(moonframe_providers::editable(), name) {
            Ok(Some(self.access.chat(name)))
        } else {
            Err(format!(
                "`{name}` may not use boards: add it to `managers` in providers/boards"
            ))
        }
    }

    fn hear(&self, host: &Handle, from: &str, heard: Heard) -> Result<(), String> {
        let views = self
            .views
            .as_ref()
            .ok_or("the boards could not be opened")?;
        let origin = host.origin();
        if let Some(command) = heard.progress {
            if agent_mod(from) != SHELL {
                return Err("only the shell manages progress".into());
            }
            return self
                .access
                .progress
                .shell(&self.access, command, host.origin(), from);
        }
        if let Some(window) = heard.revoke {
            if agent_mod(from).split('#').next() == Some(SHELL) {
                let chat = self.access.chat(&window);
                // First, as the other may fail.
                views.end(&window);
                self.access.revoke(&self.desk, &chat)?;
            }
            return Ok(());
        }
        if heard.leave {
            views.leave(from, origin);
        }
        if let Some(board) = heard.watch {
            let turn = views.turn(from, origin);
            match self.chat(from)? {
                Some(chat) if !self.access.allowed(&self.desk, &chat, &board)? => {
                    self.ask(views, (from, origin, turn), chat, board)?;
                },
                chat => views.show(from, origin, turn, (&board, chat.as_deref()))?,
            }
        }
        if let Some(board) = heard.remove {
            if !self.managers.allows(from) {
                return Err("only the user removes a board".to_owned());
            }
            self.desk
                .done(&json!({ "ask": "remove", "board": board }))?;
        }
        let done = [
            heard.change.map(|did| {
                (
                    did.id,
                    json!({ "ask": "change", "seen": did.seen, "ops": did.ops }),
                )
            }),
            heard
                .undo
                .map(|id| (id, json!({ "ask": "undo", "again": false }))),
            heard
                .redo
                .map(|id| (id, json!({ "ask": "undo", "again": true }))),
        ];
        // Only of what it shows, which it was allowed.
        let done_there = |id: &str, mut asked: Value| {
            let board = views.board(from, origin).ok_or("it shows no board")?;
            asked["board"] = board.into();
            asked["id"] = id.into();
            asked["by"] = YOU.into();
            self.desk.done(&asked)
        };
        if let Some(says) = heard.note {
            let what = if says.settle {
                "settle"
            } else {
                "reply"
            };
            let note = json!({ "do": what, "thread": says.thread, "text": says.text });
            let error = done_there(&says.id, json!({ "ask": "note", "note": note })).err();
            let told = json!({ "id": says.id, "error": error });
            views.send(origin, from, &json!({ "noted": told }));
        }
        for (id, asked) in done.into_iter().flatten() {
            let answer = done_there(&id, asked);
            let told = match answer {
                Ok(answer) => json!({ "id": id, "revision": answer["revision"] }),
                Err(error) => json!({ "id": id, "error": error }),
            };
            views.send(origin, from, &json!({ "changed": told }));
        }
        Ok(())
    }

    /// Asks the user whether `chat` may use `board`, and shows it if so and
    /// the view still wants it.
    fn ask(
        &self,
        views: &Arc<Views>,
        (from, origin, turn): (&str, Origin, Turn),
        chat: String,
        board: String,
    ) -> Result<(), String> {
        views.send(
            origin,
            from,
            &json!({ "board": { "id": board, "state": "asking" } }),
        );
        let (views, desk, access) = (
            Arc::clone(views),
            Arc::clone(&self.desk),
            Arc::clone(&self.access),
        );
        let from = from.to_owned();
        // Now, not when the thread runs: the chat may be gone by then.
        let went = access.went(&chat);
        std::thread::Builder::new()
            .name("boards-ask".to_owned())
            .spawn(move || {
                let entered = access.enter_since(went, &desk, &chat, &board);
                let (state, shown) = match entered {
                    Ok(()) => (
                        "unavailable",
                        views.show(&from, origin, turn, (&board, Some(&chat))),
                    ),
                    Err(error) => ("refused", Err(error)),
                };
                if let Err(error) = shown {
                    let told = json!({ "id": board, "state": state, "error": error });
                    views.tell(&from, origin, turn, &json!({ "board": told }));
                }
            })
            .map(drop)
            .map_err(|error| format!("the user can't be asked: {error}"))
    }
}

impl Drop for Boards {
    fn drop(&mut self) {
        self.access.close();
        self.answering = None;
        if let Some(views) = &self.views {
            views.close();
        }
        self.desk.close();
    }
}

/// Where agents ask: the same across launches, as chats outlive the app, and
/// another for each app and profile.
fn address(provider: &Path, key: &Path) -> PathBuf {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    (provider, key).hash(&mut hasher);
    socket::address(&format!("boards-{:016x}.sock", hasher.finish()))
}

impl Native for Boards {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.managers = Mods::from_settings(host.settings(), "managers");
        host.publish_json(&match self.open(host) {
            Ok(()) => json!({ "available": true }),
            Err(error) => json!({ "available": false, "error": error }),
        });
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // The host's own news, such as which project a terminal is in.
        if from.is_empty() {
            return;
        }
        let done = serde_json::from_value::<Heard>(to_json(&message))
            .map_err(|error| error.to_string())
            .and_then(|heard| self.hear(host, from, heard));
        if let Err(error) = done {
            let told = Data::map([
                ("state", Data::from("unavailable")),
                ("error", error.into()),
            ]);
            host.send(from, Data::map([("board", told)]));
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
