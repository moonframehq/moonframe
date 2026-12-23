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
//! - `{ export = chat, note?, title?, to?, show? }` zips all of it (see `export`).
//! - `{ focus = chat }`: a chat a view shows. The last four shown, in any
//!   window, are shared whole; the others share their last few entries.
//! - Anything else looks for agents again and publishes.
//!
//! `app.chat` is `{ available, reason?, warning?, program, agents, default,
//! cwd, chats, controls }`, where `controls[agent]` is `{ name, mode?, model?,
//! effort?, settings }`, the pickers of a chat not started yet, in the shape
//! of a chat's `view` (none before the agent first ran); a chat is `{ id, owner, agent, cwd, created, status,
//! error?, session?, view? }` with `status` `"starting" "live"
//! "reconnecting" "ended" "failed"` and `view` what a view draws (see
//! moonframe-chat-view's `ChatView`): whole for the chats shown, its last
//! rows for the others. With `[settings] raw = true` a chat also carries
//! herdr's own `transcript` (see `project`). `[settings] keep` is how many
//! chats are remembered (24, at most 200) before the oldest ended ones go.
//! When all of them are more than one publish holds, those not shown
//! last share less, the oldest first: a `view` without `rows`, at worst none.
//!
//! A starter can read a page of its own chat’s tool result with
//! `{ tool_output = output_key, chat, page = 0 }`. The reply carries
//! `text` and `more`. Each page holds up to 4096 Unicode characters.

// keep-sorted start
mod asks;
mod auto;
mod commands;
mod export;
mod keep;
mod offers;
mod output;
#[cfg(unix)]
mod own;
mod place;
mod program;
mod project;
mod recording;
mod room;
mod shown;
// keep-sorted end

#[cfg(unix)]
mod link;

use {
    herdr_chat_protocol::{Command, CommandId, Cursor, EndpointId, Transcript},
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

#[cfg(unix)]
use std::os::unix::net::UnixStream;

/// Commands a chat holds until it attaches. Commands go out on Unix alone.
#[cfg(unix)]
const MAX_HELD: usize = 8;

/// Makes the provider, for the app's registry.
pub fn native() -> Box<dyn Native> {
    Box::new(Chats::default())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Starting,
    // Only an attached chat is live, and chats attach on Unix alone.
    #[cfg_attr(not(unix), allow(dead_code))]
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
    #[cfg(unix)]
    pub(crate) writer: Option<UnixStream>,
    /// Commands sent before it attached, sent as it does.
    pub(crate) held: Vec<(CommandId, Command)>,
    pub(crate) closing: bool,
}

/// A command sent and not yet acknowledged: whom to answer. Commands go
/// out on Unix alone.
#[cfg_attr(not(unix), allow(dead_code))]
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
    #[cfg_attr(not(unix), allow(dead_code))]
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
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) builds: bool,
    /// Prompts ask for suggestions (`[settings] suggests`, on unless false).
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) suggests: bool,
    /// The chats Auto is on in.
    pub(crate) autos: HashMap<String, auto::Auto>,
}

impl State {
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn chat(&self, id: &str) -> Option<&Chat> {
        self.chats.iter().find(|chat| chat.id == id)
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
        self.chats.iter_mut().find(|chat| chat.id == id)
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
    /// Chats start asking when no mode was picked (`asks`).
    asks: bool,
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
        let home = std::env::var_os("HOME").map(PathBuf::from);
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
            .map(|path| expand(path, home.as_deref()));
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
        (self.raw, self.asks) = (on("raw"), on("asks"));
        lock(&self.state).builds = on("builds");
        lock(&self.state).suggests = settings.get("suggests") != Some(&Value::Bool(false));
        self.cwd = match settings.get("cwd").and_then(Value::as_str) {
            Some(cwd) if cwd.starts_with(place::USER) => {
                place::own(cwd, moonframe_providers::editable())?
            },
            Some(cwd) => expand(cwd, home.as_deref()),
            None => repository(host.dir()).unwrap_or_else(|| home.clone().unwrap_or_default()),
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
        self.look_for_agents();
        lock(&self.state).dirty = true;
        self.publish(host);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        self.drive_autos();
        {
            let mut state = lock(&self.state);
            if state.ticking && now_ms().saturating_sub(state.published_ms) >= 1000 {
                state.dirty = true;
            }
        }
        self.publish(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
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
        for chat in &mut state.chats {
            if chat.agent == recording::AGENT {
                end_chat(chat);
                continue;
            }
            #[cfg(unix)]
            if let Some(writer) = chat.writer.take() {
                let _ = writer.shutdown(std::net::Shutdown::Both);
            }
        }
        drop(state);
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
            lock(&self.state).shown.show(chat);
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
            "start" => self
                .start_chat(host, owner, message)
                .map(|(chat, cwd)| Some(json!({ "chat": chat, "cwd": cwd }))),
            "resume" => self.resume(host, owner, text("resume").unwrap_or_default()),
            "export" => export::start(
                &self.state,
                host,
                (from, owner),
                text("export").unwrap_or_default(),
                message,
            ),
            "close" => self.close(host, owner, text("close").unwrap_or_default()),
            "auto" | "auto_hold" => self.set_auto(owner, text("chat").unwrap_or_default(), message),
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

    fn start_chat(
        &mut self,
        host: &Handle,
        owner: &str,
        message: &Value,
    ) -> Result<(String, String), String> {
        let agent = message
            .get("start")
            .and_then(Value::as_str)
            .filter(|agent| !agent.is_empty())
            .unwrap_or(&self.default_agent)
            .to_owned();
        if agent == recording::AGENT && self.fixture.is_none() {
            return Err(self
                .fixture_error
                .clone()
                .unwrap_or_else(|| "Mockup needs a configured chat fixture".into()));
        }
        if !agent
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!("`{agent}` is not an agent's name"));
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let context = commands::context_of(message)?;
        let settings = offers::settings(message, &agent, &lock(&self.state).offers)?;
        let asked = message.get("cwd").and_then(Value::as_str);
        let cwd = match asked {
            Some(cwd) if cwd.starts_with(place::USER) => {
                place::own(cwd, moonframe_providers::editable())?
            },
            Some(cwd) => expand(cwd, home.as_deref()),
            None => self.cwd.clone(),
        };
        let context = context.map(|context| place::named(context, asked.unwrap_or(""), &cwd));
        if !cwd.is_absolute() || !cwd.is_dir() {
            return Err(format!("{} is not a folder", cwd.display()));
        }
        let load = message
            .get("load")
            .and_then(Value::as_str)
            .map(str::to_owned);
        self.serial += 1;
        let id = format!("{}-{}", now_ms(), self.serial);
        {
            let mut state = lock(&self.state);
            state.chats.insert(0, Chat {
                id: id.clone(),
                owner: owner.to_owned(),
                agent: agent.clone(),
                cwd: cwd.display().to_string(),
                created: now_ms(),
                pid: None,
                endpoint: None,
                session: load.clone(),
                phase: Phase::Starting,
                context,
                settings,
                transcript: None,
                output_revisions: output::Revisions::default(),
                cursor: None,
                #[cfg(unix)]
                writer: None,
                held: Vec::new(),
                closing: false,
            });
            keep::trim(&mut state, agent == recording::AGENT, self.keep);
            if self
                .output_cache
                .as_ref()
                .is_some_and(|cached| state.chat(cached.chat_id()).is_none())
            {
                self.output_cache = None;
            }
            state.shown.show(&id);
            state.unsaved |= agent != recording::AGENT;
        }
        self.launch(host, &id, &agent, &cwd, load);
        Ok((id, cwd.display().to_string()))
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
                        mcp_servers: &moonframe_providers::mcp::servers("", &agent),
                    },
                    || fixture.is_some() && lock(&shared).detached,
                );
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
                        state.dirty = true;
                        drop(state);
                        attach(shared, host, id, endpoint);
                    },
                    Err(error) => {
                        chat.phase = Phase::Failed(error.clone());
                        chat.held.clear();
                        state.settle(&host, &id, &error);
                        state.dirty = true;
                    },
                }
            });
        match spawned {
            Ok(starting) if scripted => {
                self.recording_starts.retain(|thread| !thread.is_finished());
                self.recording_starts.push(starting);
            },
            Ok(_) => {},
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
        end_chat(&mut chat);
        state.settle(host, id, "the chat was closed");
        state.unsaved |= chat.agent != recording::AGENT;
        if self
            .output_cache
            .as_ref()
            .is_some_and(|cached| cached.chat_id() == id)
        {
            self.output_cache = None;
        }
        Ok(Some(json!({ "chat": id })))
    }

    /// Sends `command` from `from` to chat `id`, or holds it while the
    /// chat is still starting; answered when the program acknowledges it.
    #[cfg(unix)]
    fn command(
        &self,
        from: &str,
        id: &str,
        command: Command,
        reply: Value,
        action: &'static str,
    ) -> Result<Option<Value>, String> {
        let mut state = lock(&self.state);
        let command = auto::mark(&mut state, id, command);
        let suggests = state.suggests;
        let chat = state
            .chat_mut(id)
            .filter(|chat| chat.owner == owner(from))
            .ok_or_else(|| "no such chat".to_owned())?;
        let command_id = CommandId::random();
        match chat.writer.as_mut() {
            Some(writer) => {
                if !link::command(writer, command_id, command, suggests) {
                    return Err("the chat's program did not take it".to_owned());
                }
            },
            None if matches!(chat.phase, Phase::Starting | Phase::Reconnecting) => {
                if chat.held.len() >= MAX_HELD {
                    return Err("the chat is still starting".to_owned());
                }
                chat.held.push((command_id, command));
            },
            None => return Err("the chat is not running".to_owned()),
        }
        state.pending.insert(command_id, Pending {
            chat: id.to_owned(),
            to: from.to_owned(),
            reply,
            action,
        });
        // Answered when the program acknowledges it.
        Ok(None)
    }

    #[cfg(not(unix))]
    fn command(
        &self,
        _from: &str,
        _id: &str,
        _command: Command,
        _reply: Value,
        _action: &'static str,
    ) -> Result<Option<Value>, String> {
        Err("chats need a Unix system for now".to_owned())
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
        let mut published = json!({
            "available": program.is_some(),
            "program": program,
            "agents": state.agents,
            "default": self.default_agent,
            "cwd": self.cwd.display().to_string(),
            "chats": [],
            "auto": auto::shared(&state),
        });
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
        let chats = room::share(&state.chats, &state.shown, self.raw, now, &published);
        published["chats"] = json!(chats);
        let controls = state.controls.clone();
        drop(state);
        match moonframe_providers::from_json(&published) {
            Ok(Data::Map(mut fields)) => {
                fields.insert("controls".to_owned(), controls);
                host.publish(Data::Map(fields));
            },
            Ok(data) => host.publish(data),
            Err(problem) => host.fail(problem.to_string()),
        }
    }

    fn save(&self, state: &State) {
        let Some(store) = &self.store else {
            return;
        };
        let records: Vec<Value> = state
            .chats
            .iter()
            .filter(|chat| chat.agent != recording::AGENT)
            .map(|chat| {
                json!({
                    "id": chat.id, "owner": chat.owner, "agent": chat.agent, "cwd": chat.cwd,
                    "created": chat.created, "pid": chat.pid,
                    "endpoint": chat.endpoint.as_ref().map(EndpointId::as_str),
                    "session": chat.session,
                    "ended": matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_)),
                })
            })
            .collect();
        if let Some(dir) = store.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let partial = store.with_extension("json.partial");
        if std::fs::write(&partial, json!({ "chats": records }).to_string()).is_ok() {
            let _ = std::fs::rename(&partial, store);
        }
    }

    /// The chats saved at the last launch: attached again where their
    /// program still runs, ended (and resumable) where it does not.
    fn restore(&mut self, host: &Handle) {
        let Some(saved) = self
            .store
            .as_ref()
            .and_then(|store| std::fs::read_to_string(store).ok())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        else {
            return;
        };
        let records = saved
            .get("chats")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut attach_to = Vec::new();
        let mut state = lock(&self.state);
        for record in records {
            let text = |key: &str| record.get(key).and_then(Value::as_str).map(str::to_owned);
            let (Some(id), Some(owner), Some(agent), Some(cwd)) =
                (text("id"), text("owner"), text("agent"), text("cwd"))
            else {
                continue;
            };
            let endpoint =
                text("endpoint").and_then(|endpoint| endpoint.parse::<EndpointId>().ok());
            let running = endpoint.as_ref().is_some_and(program::alive)
                && record.get("ended") != Some(&Value::Bool(true));
            if running && let Some(endpoint) = &endpoint {
                attach_to.push((id.clone(), endpoint.clone()));
            }
            state.chats.push(Chat {
                id,
                owner,
                agent,
                cwd,
                created: record
                    .get("created")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
                pid: record
                    .get("pid")
                    .and_then(Value::as_u64)
                    .and_then(|pid| u32::try_from(pid).ok()),
                endpoint,
                session: text("session"),
                phase: if running {
                    Phase::Reconnecting
                } else {
                    Phase::Ended("the chat ended while the app was closed".to_owned())
                },
                context: None,
                settings: None,
                transcript: None,
                output_revisions: output::Revisions::default(),
                cursor: None,
                #[cfg(unix)]
                writer: None,
                held: Vec::new(),
                closing: false,
            });
        }
        drop(state);
        for (id, endpoint) in attach_to {
            attach(Arc::clone(&self.state), host.clone(), id, endpoint);
        }
    }
}

#[cfg(unix)]
fn attach(shared: Shared, host: Handle, id: String, endpoint: EndpointId) {
    link::attach(shared, host, id, endpoint);
}

#[cfg(not(unix))]
fn attach(shared: Shared, _host: Handle, id: String, _endpoint: EndpointId) {
    let mut state = lock(&shared);
    if let Some(chat) = state.chat_mut(&id) {
        chat.phase = Phase::Failed("chats need a Unix system for now".to_owned());
    }
}

/// Ends a chat's program, when it is still the one the chat started.
fn end_chat(chat: &mut Chat) {
    #[cfg(unix)]
    if let Some(writer) = chat.writer.take() {
        let _ = writer.shutdown(std::net::Shutdown::Both);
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

fn expand(path: &str, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ if path == "~" => home.map(Path::to_path_buf).unwrap_or_default(),
        _ => PathBuf::from(path),
    }
}

/// The git repository holding the app the provider folder `dir` is in.
fn repository(dir: &Path) -> Option<PathBuf> {
    let start = dir.join("..").join("..");
    let start = std::path::absolute(&start).unwrap_or(start);
    let start = start.canonicalize().unwrap_or(start);
    start
        .ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_path_buf)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
