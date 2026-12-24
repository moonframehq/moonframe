//! The `chat` native provider: conversations with coding agents, each run
//! by Sheprd's chat program (`sheprd-acp`) with no view of its own,
//! attached over its chat protocol, and shared as `app.chat` for mods to
//! draw.
//!
//! A chat is one agent session that takes prompt after prompt. Its program
//! runs in a process group of its own, so it outlives the app: the next
//! launch attaches to it again and gets only what it missed. A chat whose
//! program ended keeps its agent session's id, so it can be resumed.
//!
//! Messages (only from mods in provider.toml's `[settings] starters`, or
//! component instances they drew; a chat obeys only the mod that started
//! it). Each may carry an `id`, which its answer `{ reply = id, action, ok,
//! error? }` carries back to the sender:
//! - `{ start = "<agent>", cwd?, load?, context? }` starts a chat in `cwd`
//!   (`user:<path>`: in the user's own folder over the app, made if missing;
//!   `user:<path>-*`: a new one with the next free number, which replaces
//!   the `*` where `context` names that folder too; else the app's
//!   repository), continuing the agent's session `load` if given; answered
//!   with `chat` and its `cwd`. `context` goes before its first prompt.
//!   `mode = "<id>"`, `settings = { [id] = value }` (the model, the effort)
//!   and `auto_accept = true` pick what it starts with, from the agent's
//!   `controls`; what is left out stays as the user last picked it. With
//!   `[settings] asks = true` Claude asks unless a mode is picked, resumed
//!   chats too, whatever its own settings say, and takes over no chat
//!   another agent started. With `builds = true` an agent changes the
//!   window whose folder it works in, and reads the app's components, without
//!   asking (see `own`).
//! - `{ warm = "<agent>", .. }`, with what `start` takes but `load` and
//!   `context`, starts the agent ahead: the next `start` that asks for the
//!   same takes it, with no wait (see `warm`). Not answered.
//! - `{ prompt = "<text>", chat, files?, context? }` sends a prompt, or
//!   queues it behind the running turn; `files` are absolute paths sent
//!   with it. `context`, a frame the app puts before the prompt (what the
//!   user is looking at), reaches the agent and is left out of the view.
//!   A prompt to a chat still starting waits for it to attach.
//! - `{ cancel = chat }`, `{ answer = chat, permission, option }`,
//!   `{ mode = "<id>", chat }`, `{ setting = "<id>", value, chat }` (a
//!   choice's id, or a boolean), `{ unqueue = "<queued id>", chat }`,
//!   `{ auto_accept = bool, chat }`: the protocol's commands of the same
//!   names. In a mode that never asks, such as Claude's
//!   `bypassPermissions`, what waits is allowed once (see `own`).
//! - `{ answer = chat, permission, answers = { "<label or words>", .. } }`
//!   answers a permission request that carries a question.
//! - `{ send_now = "<queued id>", chat }` sends a queued prompt ahead of
//!   the others: into the running turn when the agent steers, else as the
//!   turn is stopped.
//! - `{ stop_activity = "<call id>", chat }` ends one sub-agent or
//!   background shell, leaving the turn running.
//! - `{ agent = "<agent>", chat }` hands the conversation to another
//!   installed agent while the chat is idle (a new chat offers them all).
//! - `{ auto = bool, chat }` has it send what its agent suggests next by
//!   itself (see `auto`, and `app.chat.auto`).
//! - `{ resume = chat }` starts an ended chat again on its agent session;
//!   `{ close = chat }` ends its program and forgets it.
//! - `{ favorite = chat, on = bool }` marks it as one to keep (see `keep`).
//! - `{ export = chat, note?, title?, to?, show? }` zips all of it (see `export`).
//! - `send_copy`, `read_copy`, `open_copy`, `show_copy` and `delete_copy`:
//!   chats to send to someone, and theirs (see `copies`).
//! - `{ focus = chat, wake? }`: a chat a view shows. The last four shown, in any
//!   window, are shared whole; the others share their last few entries. With
//!   `[settings] wakes = true`, `wake = true` resumes one whose program ended
//!   while the app was closed (see `wake`): only for what the user asked.
//! - What `versions` lists: a window's versions, and the UIs saved from them.
//! - Anything else looks for agents again and publishes.
//!
//! `app.chat` is `{ available, reason?, warning?, program, agents, default,
//! cwd, chats, controls, list_only_mods? }`, where `controls[agent]` is `{ name,
//! mode?, model?, effort?, settings }`, the pickers of a chat not started yet, in the shape
//! of a chat's `view` (none before the agent first ran); a chat is `{ id,
//! owner, agent, cwd, created, status, error?, session?, favorite, waiting,
//! view? }`, with `status` `"starting" "live" "reconnecting" "ended"
//! "failed"`, `waiting` while its agent asks something, and `view` what a view draws (see
//! moonframe-chat-view's `ChatView`): whole for the chats shown, its last
//! rows for the others. With `[settings] raw = true` a chat also carries
//! herdr's own `transcript` (see `project`). `default` is the agent a new
//! chat starts with: `[settings] agent`, or while that is not installed here
//! the first that is (see `missing`). `[settings] keep` is how many
//! chats are remembered (24, at most 200) before the oldest ended ones go.
//! When all of them are more than one publish holds, those not shown
//! last share less, the oldest first: a `view` without `rows`, at worst none.
//!
//! That is what the app's own mods get. The app gives a mod of an installed
//! package the list of chats alone, unless the user allowed it to read them,
//! and so it does those `[settings] list_only` names, a name ending in `*`
//! standing for all that start so (moonframe-core's `chats`): no row, question
//! or queued prompt, and `list_only = true`. The names are shared as
//! `list_only_mods`.
//!
//! A starter can read a page of its own chat’s tool result with
//! `{ tool_output = output_key, chat, page = 0 }`. The reply carries
//! `text` and `more`. Each page holds up to 4096 Unicode characters.

// keep-sorted start
mod asks;
mod auto;
mod bar;
mod commands;
mod connection;
mod copies;
pub mod copy;
mod export;
mod hold;
mod keep;
mod link;
mod missing;
mod offers;
mod output;
mod own;
mod place;
mod program;
mod project;
mod recording;
mod room;
mod shown;
mod start;
mod store;
mod versions;
mod wake;
mod warm;
// keep-sorted end

use {
    herdr_chat_protocol::{Command, CommandId, Cursor, EndpointId, Transcript},
    link::attach,
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, owner, to_json},
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        ffi::OsString,
        path::{Path, PathBuf},
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        thread,
        time::{SystemTime, UNIX_EPOCH},
    },
};

/// Makes the provider, for the app's registry.
pub fn native() -> Box<dyn Native> {
    Box::new(Chats::default())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Starting,
    Live,
    Reconnecting,
    Ended(String),
    Failed(String),
}

pub(crate) struct Chat {
    pub(crate) id: String,
    pub(crate) owner: String,
    pub(crate) agent: String,
    pub(crate) cwd: String,
    pub(crate) created: u64,
    pub(crate) pid: Option<u32>,
    pub(crate) endpoint: Option<EndpointId>,
    pub(crate) session: Option<String>,
    pub(crate) phase: Phase,
    /// The context `start` gave, put before the first prompt.
    pub(crate) context: Option<String>,
    /// The settings `start` picked, encoded, for a session not opened yet.
    pub(crate) settings: Option<String>,
    pub(crate) transcript: Option<Transcript>,
    pub(crate) output_revisions: output::Revisions,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) writer: Option<connection::Line>,
    /// Commands that wait, in order (see `hold`).
    pub(crate) held: Vec<(CommandId, Command)>,
    pub(crate) closing: bool,
    /// The user keeps it: never dropped for being old.
    pub(crate) favorite: bool,
}

impl Chat {
    /// A new chat of `owner`'s with `agent`, working in `cwd`, whose program
    /// is not started yet.
    pub(crate) fn starting(id: String, owner: String, agent: String, cwd: String) -> Self {
        Self {
            id,
            owner,
            agent,
            cwd,
            created: now_ms(),
            pid: None,
            endpoint: None,
            session: None,
            phase: Phase::Starting,
            context: None,
            settings: None,
            transcript: None,
            output_revisions: output::Revisions::default(),
            cursor: None,
            writer: None,
            held: Vec::new(),
            closing: false,
            favorite: false,
        }
    }
}

/// A command sent and not yet acknowledged: whom to answer.
pub(crate) struct Pending {
    /// The chat it went to: answered with an error if it goes first.
    pub(crate) chat: String,
    /// Who sent it, and so gets the answer: a mod or an instance it drew.
    pub(crate) to: String,
    pub(crate) reply: Value,
    pub(crate) action: &'static str,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) chats: Vec<Chat>,
    /// The chat started ahead of its first prompt, shared with no mod.
    pub(crate) warm: Option<warm::Warm>,
    pub(crate) pending: HashMap<CommandId, Pending>,
    pub(crate) agents: Vec<String>,
    /// What each agent offers a new chat, and that as `app.chat.controls`,
    /// converted once as it changes rather than at every publish.
    pub(crate) offers: Vec<offers::Offer>,
    pub(crate) controls: Data,
    pub(crate) shown: shown::Shown,
    /// Something changed since the last publish.
    pub(crate) dirty: bool,
    /// A chat shows a clock that moves, so it is shared again each second,
    /// and when it last was (Unix ms).
    pub(crate) ticking: bool,
    pub(crate) published_ms: u64,
    /// The chats' records changed since they were last saved.
    pub(crate) unsaved: bool,
    /// The provider was dropped (a reload, the app quitting): connections
    /// end, the chats' programs keep running for the next attach.
    pub(crate) detached: bool,
    /// Agents change their own windows without asking (`builds`).
    pub(crate) builds: bool,
    /// Prompts ask for suggestions (`[settings] suggests`, on unless false).
    pub(crate) suggests: bool,
    /// Chats someone sent.
    pub(crate) copies: copies::Copies,
    /// Versions of the chats' windows, and the UIs saved from them.
    pub(crate) versions: versions::Versions,
    /// Auto, by chat.
    pub(crate) autos: auto::Autos,
    /// The apps kept in the activity bar, and those taken off it.
    pub(crate) bar: bar::Bar,
}

impl State {
    pub(crate) fn chat(&self, id: &str) -> Option<&Chat> {
        let warm = self.warm.iter().map(|warm| &warm.chat);
        self.chats.iter().chain(warm).find(|chat| chat.id == id)
    }

    /// Chat `id` changed, so what is shared did, unless no mod sees it yet.
    pub(crate) fn touch(&mut self, id: &str) {
        self.dirty |= !self.is_warm(id);
    }

    /// Answers, with `why`, every command `chat` never acknowledged, keeping
    /// commands still buffered in `chat.held` when `include_held` is false so
    /// a reconnect cannot execute a command the caller was already told failed.
    pub(crate) fn settle_with_held(
        &mut self,
        host: &Handle,
        chat: &str,
        why: &str,
        include_held: bool,
    ) {
        let held_ids: Vec<CommandId> = if include_held {
            Vec::new()
        } else {
            self.chat(chat)
                .map(|c| c.held.iter().map(|(id, _)| *id).collect())
                .unwrap_or_default()
        };
        let unanswered: Vec<CommandId> = self
            .pending
            .iter()
            .filter(|(id, pending)| pending.chat == chat && !held_ids.contains(id))
            .map(|(id, _)| *id)
            .collect();
        for id in unanswered {
            if let Some(pending) = self.pending.remove(&id) {
                let answer = json!({
                    "reply": pending.reply, "action": pending.action, "ok": false, "error": why,
                });
                send(host, &pending.to, &answer);
            }
        }
    }

    /// Answers, with `why`, every command `chat` never acknowledged.
    pub(crate) fn settle(&mut self, host: &Handle, chat: &str, why: &str) {
        self.settle_with_held(host, chat, why, true);
    }

    pub(crate) fn chat_mut(&mut self, id: &str) -> Option<&mut Chat> {
        let warm = self.warm.iter_mut().map(|warm| &mut warm.chat);
        self.chats.iter_mut().chain(warm).find(|chat| chat.id == id)
    }
}

pub(crate) type Shared = Arc<Mutex<State>>;

pub(crate) fn lock(shared: &Mutex<State>) -> MutexGuard<'_, State> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn send(host: &Handle, to: &str, answer: &Value) {
    if let Ok(data) = moonframe_providers::from_json(answer) {
        host.send(to, data);
    }
}

pub(crate) fn send_to(
    host: &Handle,
    origin: moonframe_providers::Origin,
    to: &str,
    answer: &Value,
) {
    if let Ok(data) = moonframe_providers::from_json(answer) {
        host.send_to_origin(origin, to, data);
    }
}

#[derive(Default)]
pub struct Chats {
    state: Shared,
    starters: Mods,
    /// `[settings] keep`: chats kept, [`keep::DEFAULT`] when not set.
    keep: Option<usize>,
    program: Option<PathBuf>,
    fixture: Option<PathBuf>,
    fixture_error: Option<String>,
    /// A recording may quit before its chat has a listening socket.
    recording_starts: Vec<thread::JoinHandle<()>>,
    /// A `program` setting that named no file, passed over for the search.
    missing: Option<PathBuf>,
    /// Look only where the settings say: no search path, no installed apps.
    isolated: bool,
    /// Share herdr's own transcript beside the view.
    raw: bool,
    /// Mods that get only the list of chats (`list_only`): the app keeps the
    /// rest from them.
    list_only: Vec<Value>,
    /// Chats start asking when no mode was picked (`asks`).
    asks: bool,
    /// A chat that ended while the app was closed resumes as it shows.
    wakes: bool,
    /// The folders agents are looked for in.
    path: OsString,
    /// Where a chat without `cwd` starts.
    cwd: PathBuf,
    /// Where the chats' records are saved, and their programs' logs go.
    store: Option<PathBuf>,
    default_agent: String,
    serial: u64,
    output_cache: Option<output::Cached>,
}

impl Native for Chats {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let settings = to_json(host.settings());
        self.starters = Mods::from_settings(host.settings(), "starters");
        self.keep = keep::from_settings(&settings);
        self.list_only = (settings.get("list_only").and_then(Value::as_array))
            .cloned()
            .unwrap_or_default();
        let home = moonframe_providers::program::home();
        self.path = if self.isolated {
            OsString::new()
        } else {
            moonframe_providers::program::search_path(
                std::env::var_os("PATH").as_deref(),
                home.as_deref(),
            )
        };
        let setting = settings
            .get("program")
            .and_then(Value::as_str)
            .filter(|path| !path.is_empty())
            .map(|path| place::expand(path, home.as_deref()));
        let (shipped, bundled) = if self.isolated {
            (Vec::new(), Vec::new())
        } else {
            let executable = std::env::current_exe().ok();
            (
                program::shipped(executable.as_deref()),
                program::bundled(home.as_deref()),
            )
        };
        let found = program::find(setting.as_deref(), &shipped, &self.path, &bundled);
        if let Some(missing) = &found.missing {
            tracing::warn!(
                "chat: `program` {} is not a file; looking for sheprd-acp instead",
                missing.display()
            );
        }
        (self.program, self.missing) = (found.program, found.missing);
        let on = |name: &str| settings.get(name).and_then(Value::as_bool) == Some(true);
        (self.raw, self.asks, self.wakes) = (on("raw"), on("asks"), on("wakes"));
        lock(&self.state).builds = on("builds");
        lock(&self.state).suggests = settings.get("suggests") != Some(&Value::Bool(false));
        self.cwd = match settings.get("cwd").and_then(Value::as_str) {
            Some(cwd) if cwd.starts_with(place::USER) => {
                place::own(cwd, moonframe_providers::editable())?
            },
            Some(cwd) => place::expand(cwd, home.as_deref()),
            None => {
                place::repository(host.dir()).unwrap_or_else(|| home.clone().unwrap_or_default())
            },
        };
        self.default_agent = settings
            .get("agent")
            .and_then(Value::as_str)
            .unwrap_or("claude")
            .to_owned();
        match recording::configure(&settings, host.dir(), self.program.as_deref()) {
            Ok(fixture) => self.fixture = fixture,
            Err(error) => self.fixture_error = Some(error),
        }
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|home| home.join(".local/state")));
        let profile = moonframe_providers::profile().unwrap_or("default");
        self.store = match settings.get("store").and_then(Value::as_str) {
            Some(store) => Some(PathBuf::from(store)),
            None => state.map(|state| state.join("moonframe/chat").join(format!("{profile}.json"))),
        };
        self.restore(host);
        let kept = self
            .store
            .as_ref()
            .map(|store| store.with_extension("copies"));
        lock(&self.state).copies = copies::Copies::restore(kept, moonframe_providers::entries());
        if on("versions") {
            let kept = self.store.as_deref().map(versions::folder);
            let mut state = lock(&self.state);
            state.versions =
                versions::Versions::restore(kept, moonframe_providers::editable(), &state.chats);
        }
        self.look_for_agents();
        lock(&self.state).dirty = true;
        self.publish(host);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        // Before anything starts the next turn.
        versions::watch(&self.state, host);
        self.send_held();
        self.drive_autos();
        {
            let mut state = lock(&self.state);
            if state.ticking && now_ms().saturating_sub(state.published_ms) >= 1000 {
                state.dirty = true;
            }
        }
        self.cool();
        self.publish(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        if self.heard_hold((host.origin(), from.to_owned()), &message) {
            if message.get("closed").is_some() {
                self.publish(host);
            }
            return;
        }
        let reply = message.get("id").cloned();
        let result = self.handle(host, from, &message);
        let answer = result.and_then(|(action, result)| match result {
            Ok(Some(extra)) => Some((action, extra)),
            // Answered when the program acknowledges it.
            Ok(None) => None,
            Err(error) => Some((action, json!({ "ok": false, "error": error }))),
        });
        if let Some((action, mut answer)) = answer {
            answer["action"] = json!(action);
            answer["reply"] = reply.unwrap_or_else(|| json!(action));
            if answer.get("ok").is_none() {
                answer["ok"] = json!(true);
            }
            send(host, from, &answer);
            if action == "tool_output" {
                return;
            }
        }
        lock(&self.state).dirty = true;
        self.publish(host);
    }
}

impl Drop for Chats {
    /// A reload or the app quitting: the connections end, so their threads
    /// do. Recordings end here; regular chats keep running for the next attach.
    fn drop(&mut self) {
        let mut state = lock(&self.state);
        state.detached = true;
        let recordings: Vec<Chat> = state
            .chats
            .extract_if(.., |chat| chat.agent == recording::AGENT)
            .collect();
        let lines = state
            .chats
            .iter_mut()
            .filter_map(|chat| chat.writer.take())
            .collect();
        let warm = state.warm.take();
        drop(state);
        for mut chat in recordings {
            end_chat(&mut chat);
        }
        // A prompt sent just before still reaches its chat.
        connection::finish(lines);
        if let Some(warm) = warm {
            warm.end();
        }
        for starting in self.recording_starts.drain(..) {
            let _ = starting.join();
        }
    }
}

type Handled = Option<(&'static str, Result<Option<Value>, String>)>;

impl Chats {
    fn handle(&mut self, host: &Handle, from: &str, message: &Value) -> Handled {
        let text = |key: &str| message.get(key).and_then(Value::as_str);
        let action = ["focus"]
            .iter()
            .chain(commands::ACTIONS)
            .chain(versions::ACTIONS)
            .copied()
            .find(|key| message.get(*key).is_some());
        let Some(action) = action else {
            self.look_for_agents();
            return None;
        };
        // Focus too: the chats shown are shared whole, so a mod that could
        // show one could read any chat.
        if !self.starters.allows(from) {
            let why = format!(
                "`{from}` may not drive chats: only the mods in providers/chat's `starters` may"
            );
            return Some((action, Err(why)));
        }
        if let Some(chat) = text("focus") {
            {
                let mut state = lock(&self.state);
                state.shown.show(chat);
                state.copies.unpin(host.origin().window());
            }
            if message.get("wake") == Some(&Value::Bool(true)) {
                self.wake(host, owner(from), chat);
            }
            return None;
        }
        let owner = owner(from);
        let refused = text("agent").filter(|_| action == "agent");
        if let Some(why) = refused.and_then(|agent| asks::refused(agent, self.asks)) {
            return Some((action, Err(why)));
        }
        let result = match action {
            "tool_output" => {
                let page = message.get("page").and_then(Value::as_u64).unwrap_or(0);
                output::page(
                    &self.state,
                    &mut self.output_cache,
                    owner,
                    text("chat").unwrap_or_default(),
                    text("tool_output").unwrap_or_default(),
                    usize::try_from(page).unwrap_or(usize::MAX),
                )
                .map(Some)
            },
            "start" => self.start_chat(host, owner, message).map(Some),
            "warm" => {
                // Nothing waits on it: a chat it can't start ahead says why
                // as it starts.
                if let Err(error) = self.warm(host, owner, message) {
                    tracing::debug!("chat: no agent started ahead: {error}");
                }
                return None;
            },
            "resume" => self.resume(host, owner, text("resume").unwrap_or_default()),
            "export" => export::start(
                &self.state,
                host,
                (from, owner),
                text("export").unwrap_or_default(),
                message,
            ),
            "send_copy" | "read_copy" | "open_copy" | "show_copy" | "delete_copy" => {
                copies::handle(&self.state, host, (from, owner), action, message)
            },
            action if versions::ACTIONS.contains(&action) => {
                versions::handle(&self.state, host, (from, owner), action, message)
            },
            "favorite" => keep::favorite(&self.state, owner, message),
            "keep_app" | "drop_app" => bar::handle(&self.state, action, message),
            "close" => self.close(host, owner, text("close").unwrap_or_default()),
            "auto" => {
                let view = (host.origin(), from.to_owned());
                self.set_auto(view, text("chat").unwrap_or_default(), message)
            },
            _ => {
                let id = commands::chat_of(action, message).unwrap_or_default();
                // A prompt without a context of its own takes its start's.
                let own = match action {
                    "prompt" => commands::context_of(message),
                    _ => Ok(None),
                };
                let context = own.map(|own| own.or_else(|| self.start_context(owner, id)));
                let command = context.and_then(|context| {
                    // The fixture keys are the words submitted in the composer.
                    let frame = context.as_deref().filter(|_| {
                        !lock(&self.state)
                            .chat(id)
                            .is_some_and(|chat| chat.agent == recording::AGENT)
                    });
                    commands::command(action, message, frame)
                });
                match command {
                    Ok(command) => {
                        let reply = message.get("id").cloned().unwrap_or_else(|| json!(action));
                        let sent = self.command(from, id, command, reply, action);
                        // The start's context belongs to the first prompt sent,
                        // even one that brought its own instead.
                        if action == "prompt"
                            && sent.is_ok()
                            && let Some(chat) = lock(&self.state).chat_mut(id)
                        {
                            chat.context = None;
                        }
                        sent
                    },
                    Err(error) => Err(error),
                }
            },
        };
        Some((action, result))
    }

    /// Starts the chat's program on a thread, then attaches to it.
    fn launch(&mut self, host: &Handle, id: &str, agent: &str, cwd: &Path, load: Option<String>) {
        let Some(program) = self.program.clone() else {
            let mut state = lock(&self.state);
            if let Some(chat) = state.chat_mut(id) {
                chat.phase = Phase::Failed("sheprd-acp is not installed".to_owned());
            }
            return;
        };
        let shared = Arc::clone(&self.state);
        let host = host.clone();
        let launched = id;
        let (id, agent, cwd, path) = (
            id.to_owned(),
            agent.to_owned(),
            cwd.to_owned(),
            self.path.clone(),
        );
        let scripted = agent == recording::AGENT;
        let log = self.store.as_ref().filter(|_| !scripted).and_then(|store| {
            let dir = store.parent()?.join("logs");
            std::fs::create_dir_all(&dir).ok()?;
            Some(dir.join(format!("{id}.log")))
        });
        let fixture = self.fixture.clone().filter(|_| scripted);
        let asks = self.asks;
        // The mod its agent writes, for the tools that speak for it.
        let window = moonframe_providers::editable()
            .and_then(|editable| place::window(&cwd, editable))
            .and_then(|window| Some(window.file_name()?.to_str()?.to_owned()));
        // A session that continues keeps its own.
        let settings = match load {
            Some(_) => None,
            None => lock(&self.state)
                .chat(&id)
                .and_then(|chat| chat.settings.clone()),
        };
        let spawned = thread::Builder::new()
            .name("chat-start".to_owned())
            .spawn(move || {
                let cancelled = || {
                    let state = lock(&shared);
                    state.chat(&id).is_none() || (scripted && state.detached)
                };
                let started = program::spawn(
                    &program::Spawn {
                        program: &program,
                        fixture: fixture.as_deref(),
                        agent: &agent,
                        cwd: &cwd,
                        load: load.as_deref(),
                        settings: settings.as_deref(),
                        asks,
                        path: &path,
                        log: log.as_deref(),
                        // No run of the app's: the server stamps its own.
                        mcp_servers: &moonframe_providers::mcp::for_window(
                            window.as_deref(),
                            &agent,
                        ),
                    },
                    |pid| {
                        if !lock(&shared).is_warm(&id) {
                            return;
                        }
                        let process = program::Process::of(pid);
                        let mut state = lock(&shared);
                        if let Some(warm) = &mut state.warm
                            && warm.chat.id == id
                        {
                            warm.process = process;
                            state.unsaved = true;
                            host.wake();
                        }
                    },
                    cancelled,
                );
                // Asked before the lock is taken, as it runs the program.
                let started = started.map_err(|error| {
                    if scripted {
                        return error;
                    }
                    missing::why(error, &agent, &program, &path, log.as_deref(), &cancelled)
                });
                let mut state = lock(&shared);
                // Closed meanwhile, or the provider is gone: nothing would
                // know of the program, so it ends.
                let detached = state.detached;
                let Some(chat) = state.chat_mut(&id).filter(|_| !detached) else {
                    if let Ok((pid, _)) = started {
                        program::end(pid);
                    }
                    return;
                };
                match started {
                    Ok((pid, endpoint)) => {
                        chat.pid = Some(pid);
                        chat.endpoint = Some(endpoint.clone());
                        chat.phase = Phase::Reconnecting;
                        state.unsaved |= !scripted;
                        state.touch(&id);
                        drop(state);
                        attach(shared, host, id, endpoint);
                    },
                    Err(error) => {
                        chat.phase = Phase::Failed(error.clone());
                        chat.held.clear();
                        state.settle(&host, &id, &error);
                        state.touch(&id);
                    },
                }
            });
        match spawned {
            Ok(starting) if scripted => {
                self.recording_starts.retain(|thread| !thread.is_finished());
                self.recording_starts.push(starting);
            },
            Ok(starting) => {
                if let Some(warm) = &mut lock(&self.state).warm
                    && warm.chat.id == launched
                {
                    warm.starting = Some(starting);
                }
            },
            Err(error) => tracing::warn!("chat: cannot start a chat: {error}"),
        }
    }

    fn resume(&mut self, host: &Handle, owner: &str, id: &str) -> Result<Option<Value>, String> {
        let (agent, cwd, session) = {
            let mut state = lock(&self.state);
            let chat = state
                .chat_mut(id)
                .filter(|chat| chat.owner == owner)
                .ok_or_else(|| "no such chat".to_owned())?;
            if !matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_)) {
                return Err("the chat is still running".to_owned());
            }
            chat.phase = Phase::Starting;
            chat.cursor = None;
            (
                chat.agent.clone(),
                PathBuf::from(&chat.cwd),
                chat.session.clone(),
            )
        };
        self.launch(host, id, &agent, &cwd, session);
        Ok(Some(json!({ "chat": id })))
    }

    fn close(&mut self, host: &Handle, owner: &str, id: &str) -> Result<Option<Value>, String> {
        let mut state = lock(&self.state);
        let at = state
            .chats
            .iter()
            .position(|chat| chat.id == id && chat.owner == owner)
            .ok_or_else(|| "no such chat".to_owned())?;
        let mut chat = state.chats.remove(at);
        chat.closing = true;
        state.versions.closed(&chat);
        state.settle(host, id, "the chat was closed");
        state.unsaved |= chat.agent != recording::AGENT;
        drop(state);
        end_chat(&mut chat);
        if self
            .output_cache
            .as_ref()
            .is_some_and(|cached| cached.chat_id() == id)
        {
            self.output_cache = None;
        }
        Ok(Some(json!({ "chat": id })))
    }

    /// Sends `command` from `from` to chat `id`, or holds it (see `hold`)
    /// while the chat is not ready for it; answered when the program acknowledges it.
    fn command(
        &self,
        from: &str,
        id: &str,
        command: Command,
        reply: Value,
        action: &'static str,
    ) -> Result<Option<Value>, String> {
        let mut state = lock(&self.state);
        let (command, answered) = auto::mark(&state, id, command);
        let suggests = state.suggests;
        let waits = hold::waits(&state, id, &command);
        let chat = state
            .chat_mut(id)
            .filter(|chat| chat.owner == owner(from))
            .ok_or_else(|| "no such chat".to_owned())?;
        let command_id = CommandId::random();
        match chat.writer.as_mut() {
            Some(writer) if !waits && chat.held.is_empty() => {
                if !link::command(writer, command_id, command, suggests) {
                    return Err("the chat's program did not take it".to_owned());
                }
            },
            None if !matches!(chat.phase, Phase::Starting | Phase::Reconnecting) => {
                return Err("the chat is not running".to_owned());
            },
            _ => {
                if !chat.hold(command_id, command) {
                    return Err("the chat is not ready yet".to_owned());
                }
            },
        }
        state.autos.answered(id, answered);
        state.pending.insert(command_id, Pending {
            chat: id.to_owned(),
            to: from.to_owned(),
            reply,
            action,
        });
        // Answered when the program acknowledges it.
        Ok(None)
    }

    /// The context `start` gave chat `id`, while its first prompt is unsent.
    fn start_context(&self, owner: &str, id: &str) -> Option<String> {
        let state = lock(&self.state);
        state
            .chat(id)
            .filter(|chat| chat.owner == owner)
            .and_then(|chat| chat.context.clone())
    }

    fn publish(&self, host: &Handle) {
        let mut state = lock(&self.state);
        if state.unsaved {
            state.unsaved = false;
            self.save(&state);
        }
        if !std::mem::take(&mut state.dirty) {
            return;
        }
        let now = now_ms();
        state.ticking = state.chats.iter().any(project::ticking);
        state.published_ms = now;
        let program = self.program.as_ref().map(|path| path.display().to_string());
        let (copies_data, copies_entries) = state.copies.shared_data();
        let mut published = json!({
            "available": program.is_some(),
            "program": program,
            "agents": state.agents,
            "default": missing::default(&self.default_agent, &state.agents),
            "cwd": self.cwd.display().to_string(),
            "chats": [],
            "saved": state.versions.shared(),
            "bar": state.bar.shared(),
            "versions": versions::shared(&state),
            "auto": auto::shared(&state),
        });
        if !self.list_only.is_empty() {
            published["list_only_mods"] = json!(self.list_only);
        }
        if self.program.is_none() {
            published["reason"] = json!(
                "sheprd-acp was not found: install Sheprd, or set `program` in \
                 providers/chat"
            );
        }
        if let Some(error) = &self.fixture_error {
            published["warning"] = json!(error);
        } else if let Some(missing) = &self.missing {
            published["warning"] = json!(format!(
                "`program` {} is not a file; sheprd-acp was looked for instead",
                missing.display()
            ));
        }
        let chats = room::share_with_reserved(
            &state.chats,
            &state.shown,
            self.raw,
            now,
            &published,
            copies_entries,
        );
        published["chats"] = json!(chats);
        let controls = state.controls.clone();
        drop(state);
        match moonframe_providers::from_json(&published) {
            Ok(Data::Map(mut fields)) => {
                fields.insert("controls".to_owned(), controls);
                fields.insert("copies".to_owned(), copies_data);
                host.publish(Data::Map(fields));
            },
            Ok(data) => host.publish(data),
            Err(problem) => host.fail(problem.to_string()),
        }
    }
}

/// Ends a chat's program, when it is still the one the chat started. It waits
/// on other programs: `chat` is out of the state, and that unlocked.
fn end_chat(chat: &mut Chat) {
    if let Some(writer) = chat.writer.take() {
        writer.close();
    }
    let alive = chat.endpoint.as_ref().is_some_and(program::alive);
    if alive && let Some(pid) = chat.pid {
        program::end(pid);
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
