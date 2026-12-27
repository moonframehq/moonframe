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
//! it; those in `keepers` may send only `keep_chats`, `hide_examples`,
//! `menu_bar` and `new_chat_keys`, see `quick`, and the `components` only
//! `history`, `read_chat` and `search`).
//! Each may carry an `id`, which its answer `{ reply = id, action, ok,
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
//!   `host = "<id>"` starts it on another of the user's computers, one of
//!   `app.chat.hosts` (see `remote`), in a folder of its own there. With it
//!   `start = ""` starts the agent `prefers` names, or, where that computer
//!   lacks it, one it has; `modes[agent]` is then the mode it starts in.
//!   `{machine}` in `context` becomes that computer's name.
//! - `{ look_host = "<id>" }` asks such a computer which agents it has;
//!   `{ look_host = true }` reads which computers there are.
//! - `{ warm = "<agent>", .. }`, with what `start` takes but `load` and
//!   `context`, starts the agent ahead: the next `start` that asks for the
//!   same takes it, with no wait (see `warm`). Not answered.
//! - `{ prompt = "<text>", chat, files?, context? }` sends a prompt, or
//!   queues it behind the running turn; `files` are absolute paths sent
//!   with it. `context`, a frame the app puts before the prompt (what the
//!   user is looking at), reaches the agent and is left out of the view.
//!   A prompt to a chat still starting waits for it to attach.
//! - A `prompt` of `!<command>` with `typed = true`, in an app with
//!   `[settings] runs = true`, runs it in the chat's folder, not through the
//!   agent (see `bang`).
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
//! - `{ open_subagent = "<call id>", chat }` shares its steps and its result in
//!   the chat's `view.opened`, until `{ close_subagent = "<call id>", chat }`.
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
//! - `history`, `search`, `open_past`, `viewing`, `read`, `move`, the folders'
//!   and `keep_chats`: every chat there was, for an app that keeps them (see
//!   `history`).
//! - `{ focus = chat, wake? }`: a chat a view shows. The last four shown, in any
//!   window, are shared whole; the others share their last few entries. With
//!   `[settings] wakes = true`, `wake = true` resumes one whose program ended
//!   while the app was closed (see `wake`): only for what the user asked.
//! - What `setup` lists: installing an agent here, and signing in to one.
//! - What `versions` lists: a window's versions, and the UIs saved from them.
//! - Anything else looks for agents again and publishes.
//!
//! `app.chat` is `{ available, reason?, warning?, program, agents, default,
//! cwd, chats, controls, hosts, setup, list_only_mods? }`, where `controls[agent]` is `{ name,
//! mode?, model?, effort?, settings }`, the pickers of a chat not started yet, in the shape
//! of a chat's `view` (none before the agent first ran); a chat is `{ id,
//! owner, agent, cwd, created, status, error?, session?, favorite, waiting,
//! asks?, unread, view?, host?, sign_in? }`, with `status` `"starting" "live" "reconnecting" "ended"
//! "failed"`, `waiting` while its agent asks something, `asks` what kind of
//! thing (`"question"`, one with choices, or `"permission"`), `unread` once
//! a turn ended while no window showed it, until one does (only in an app
//! that keeps a history), and `view` what a view draws (see
//! moonframe-chat-view's `ChatView`): whole for the chats shown, its last
//! rows for the others. With `[settings] raw = true` a chat also carries
//! herdr's own `transcript` (see `project`). `host` is the computer a chat runs
//! on, nil for this one: `{ id, name, away?, mod?, tools }`, with why it can't be
//! reached now, the mod its window runs as, and what of this computer its agent
//! may use, which `{ tools = chat, .. }` changes (see `remote::tools`). `hosts` are the user's others:
//! `{ id, name, state, error?, agents?, controls? }`, with `state` `"unknown"
//! "looking" "failed" "ready"`. `default` is the agent a new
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
//! `{ earlier = key, chat }` reads the rows before the first one it has (see
//! `earlier`).

// keep-sorted start
mod asks;
mod auto;
mod bang;
mod bar;
mod caller;
mod commands;
mod connection;
mod copies;
pub mod copy;
mod earlier;
mod examples;
mod export;
mod history;
mod hold;
mod keep;
mod kept;
mod launch;
mod link;
mod missing;
mod offers;
mod output;
mod own;
mod place;
mod program;
mod project;
mod publish;
mod quick;
mod recording;
mod remote;
mod room;
#[cfg(unix)]
mod scheduler;
mod setup;
mod shown;
mod start;
mod store;
mod subagents;
mod versions;
mod wake;
mod warm;
// keep-sorted end

pub use copies::{Fill, set_copy_fill};

use {
    herdr_chat_protocol::{Command, CommandId, Cursor, EndpointId, Transcript},
    link::attach,
    moonframe_core::Data,
    moonframe_providers::{Components, Handle, Mods, Native, owner, to_json},
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        ffi::OsString,
        path::PathBuf,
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
    /// A path on `host`, when that is set: never to be read here.
    pub(crate) cwd: String,
    /// The computer its agent runs on, when that is another (see `remote`).
    pub(crate) host: Option<remote::Host>,
    pub(crate) created: u64,
    pub(crate) pid: Option<u32>,
    pub(crate) endpoint: Option<EndpointId>,
    pub(crate) session: Option<String>,
    pub(crate) phase: Phase,
    /// The context `start` gave, put before the first prompt.
    pub(crate) context: Option<String>,
    /// Nothing was sent yet: its first prompt also brings the words the app
    /// has for every new chat (`mcp::offer_words`).
    pub(crate) fresh: bool,
    /// The settings `start` picked, encoded, for a session not opened yet.
    pub(crate) settings: Option<String>,
    /// The names of the MCP servers its program was started with: an agent may
    /// have others of its own, under any name.
    pub(crate) given: Vec<String>,
    pub(crate) transcript: Option<Transcript>,
    pub(crate) output_revisions: output::Revisions,
    /// The sub-agents whose steps a view shows.
    pub(crate) opened: subagents::Opened,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) writer: Option<connection::Line>,
    /// Commands that wait, in order (see `hold`).
    pub(crate) held: Vec<(CommandId, Command)>,
    pub(crate) closing: bool,
    /// The user keeps it: never dropped for being old.
    pub(crate) favorite: bool,
    /// What the history has of it.
    pub(crate) past: history::Past,
    /// The commands the user ran in it (`bang`).
    pub(crate) ran: bang::Runs,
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
            host: None,
            created: now_ms(),
            pid: None,
            endpoint: None,
            session: None,
            phase: Phase::Starting,
            context: None,
            fresh: false,
            settings: None,
            given: Vec::new(),
            transcript: None,
            output_revisions: output::Revisions::default(),
            opened: subagents::Opened::default(),
            cursor: None,
            writer: None,
            held: Vec::new(),
            closing: false,
            favorite: false,
            past: history::Past::default(),
            ran: bang::Runs::default(),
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
    #[cfg(unix)]
    scheduler: scheduler::Runtime,
    pub(crate) chats: Vec<Chat>,
    /// The chat started ahead of its first prompt, shared with no mod.
    pub(crate) warm: Option<warm::Warm>,
    pub(crate) pending: HashMap<CommandId, Pending>,
    pub(crate) agents: Vec<String>,
    /// What each agent offers a new chat, and that as `app.chat.controls`,
    /// converted once as it changes rather than at every publish.
    pub(crate) offers: Vec<offers::Offer>,
    pub(crate) controls: Data,
    /// The slash commands each agent offered as it last ran.
    pub(crate) commands: offers::Commands,
    /// Installing an agent, and signing in to one.
    pub(crate) setup: setup::Setup,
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
    /// The chats the app ships to try.
    pub(crate) examples: examples::Examples,
    /// Every chat there was, with `[settings] history`.
    pub(crate) history: history::History,
    /// Versions of the chats' windows, and the UIs saved from them.
    pub(crate) versions: versions::Versions,
    /// Chats on the user's other computers.
    pub(crate) remote: remote::Remote,
    /// Auto, by chat.
    pub(crate) autos: auto::Autos,
    /// The apps kept in the activity bar, and those taken off it.
    pub(crate) bar: bar::Bar,
    /// Those a plugin keeps however old.
    pub(crate) kept: kept::Kept,
    /// A new chat from any other app.
    pub(crate) quick: quick::Quick,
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
    /// commands still buffered in `chat.held`, or waiting for their files, when `include_held` is false so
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
                .map(|c| {
                    let held = c.held.iter().map(|(id, _)| *id);
                    held.chain(c.uploading()).collect()
                })
                .unwrap_or_default()
        };
        let unanswered: Vec<CommandId> = self
            .pending
            .iter()
            .filter(|(id, pending)| pending.chat == chat && !held_ids.contains(id))
            .map(|(id, _)| *id)
            .collect();
        for id in unanswered {
            self.refuse(host, id, why);
        }
    }

    /// Answers the command `id`, with `why` it is not done.
    pub(crate) fn refuse(&mut self, host: &Handle, id: CommandId, why: &str) {
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        let answer = json!({
            "reply": pending.reply, "action": pending.action, "ok": false, "error": why,
        });
        send(host, &pending.to, &answer);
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
    #[cfg(unix)]
    scheduler: Option<scheduler::Bridge>,
    state: Shared,
    starters: Mods,
    /// Mods that may only change what [`KEEPS`] names (`keepers`).
    keepers: Mods,
    /// Components that may only read the history (`components`).
    components: Components,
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
    /// The user may run commands in a chat (`runs`, see `bang`).
    runs: bool,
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
        caller::offer(&self.state);
        let settings = to_json(host.settings());
        self.starters = Mods::from_settings(host.settings(), "starters");
        self.keepers = Mods::from_settings(host.settings(), "keepers");
        self.components = Components::from_settings(host.settings(), "components");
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
        self.runs = on("runs");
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
        let saved = self.saved();
        lock(&self.state).shown = shown::Shown::restore(&saved["shown"]);
        // Where the chats that are not loaded work, unless nobody can tell.
        let unloaded = if on("history") {
            self.open_history(host, &settings)
        } else {
            Some(Vec::new())
        };
        #[cfg(unix)]
        let scheduler_enabled = settings["scheduler"] == "schedules" && self.store.is_some();
        #[cfg(unix)]
        if scheduler_enabled {
            // restore() starts link threads immediately. Never answer a
            // permission before the worker has recovered durable guards.
            lock(&self.state).scheduler.begin_recovery();
        }
        self.find_hosts(&settings);
        self.restore(&saved, host);
        self.launched();
        let kept = self
            .store
            .as_ref()
            .map(|store| store.with_extension("copies"));
        lock(&self.state).copies = copies::Copies::restore(kept, moonframe_providers::entries());
        let read = self
            .store
            .as_ref()
            .map(|store| store.with_extension("examples.json"));
        lock(&self.state).examples = examples::Examples::restore(
            &examples::folder(host.dir()),
            read,
            moonframe_providers::entries(),
        );
        if on("versions") {
            let kept = self.store.as_deref().map(versions::folder);
            let mut state = lock(&self.state);
            let cwds = unloaded.map(|mut cwds| {
                cwds.extend(state.chats.iter().map(|chat| chat.cwd.clone()));
                cwds
            });
            state.versions =
                versions::Versions::restore(kept, moonframe_providers::editable(), cwds.as_deref());
        }
        #[cfg(unix)]
        if scheduler_enabled && let Some(store) = &self.store {
            self.scheduler = scheduler::Bridge::start(host, self.state.clone(), store);
        }
        self.look_for_agents(host);
        lock(&self.state).dirty = true;
        self.publish(host);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        // Before anything starts the next turn.
        versions::watch(&self.state, host);
        self.send_held();
        self.tick_remote(host);
        self.drive_autos();
        #[cfg(unix)]
        self.tick_scheduler(host);
        self.tick_history(host);
        self.tick_setup(host);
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
        #[cfg(unix)]
        if message.get("scheduler").is_some() {
            if scheduler::is_page(from)
                && let Some(bridge) = &self.scheduler
            {
                bridge.ui(message);
            }
            return;
        }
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
            // What it answers with is no part of `app.chat`.
            if matches!(action, "earlier" | "tool_output") {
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
        state.hang_up();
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
        let history = state.close_history();
        let setup = state.setup.stop();
        drop(state);
        setup::wait(setup);
        for mut chat in recordings {
            end_chat(&mut chat);
        }
        // A prompt sent just before still reaches its chat.
        connection::finish(lines);
        if let Some(warm) = warm {
            #[cfg(unix)]
            let id = warm.chat.id.clone();
            warm.end();
            #[cfg(unix)]
            if let Some(b) = &self.scheduler {
                b.forget(&id)
            }
        }
        for starting in self.recording_starts.drain(..) {
            let _ = starting.join();
        }
        if let Some(thread) = history {
            history::finish(thread);
        }
    }
}

/// What a page of settings may change, without driving chats.
const KEEPS: &[&str] = &["hide_examples", "keep_chats", "menu_bar", "new_chat_keys"];

type Handled = Option<(&'static str, Result<Option<Value>, String>)>;

impl Chats {
    fn handle(&mut self, host: &Handle, from: &str, message: &Value) -> Handled {
        let text = |key: &str| message.get(key).and_then(Value::as_str);
        let action = ["focus"]
            .iter()
            .chain(commands::ACTIONS)
            .chain(setup::ACTIONS)
            .chain(versions::ACTIONS)
            .copied()
            .find(|key| message.get(*key).is_some());
        let Some(action) = action else {
            self.look_for_agents(host);
            return None;
        };
        // Focus too: the chats shown are shared whole, so a mod that could
        // show one could read any chat.
        let keeps = KEEPS.contains(&action) && self.keepers.allows(from);
        // One message asks for one thing: another action would have come first.
        let reads = history::READS.contains(&action) && self.components.allows(from);
        if !keeps && !reads && !self.starters.allows(from) {
            let why = format!(
                "`{from}` may not drive chats: only the mods in providers/chat's `starters` may"
            );
            return Some((action, Err(why)));
        }
        if let Some(chat) = text("focus") {
            {
                let mut state = lock(&self.state);
                state.show(chat);
                state.fill(chat);
                state.copies.unpin(host.origin().window());
            }
            if message.get("wake") == Some(&Value::Bool(true)) {
                lock(&self.state).reach(chat);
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
            _ if self.asks_history(action, message) => {
                self.ask_history(host, (from, owner), action, message)
            },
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
            "earlier" => earlier::ask(&self.state, (from, owner), message),
            "open_subagent" | "close_subagent" => subagents::handle(
                &self.state,
                (host.origin().window(), owner),
                action,
                message,
            ),
            "look_host" => self.look_host(message),
            "prompt" if self.runs && bang::typed(message).is_some() => {
                self.shell(host, owner, message)
            },
            "tools" => self.set_tools(host, (from, owner), message),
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
            "show_example" | "read_examples" | "hide_examples" => {
                lock(&self.state).examples.handle(action, message)
            },
            action if versions::ACTIONS.contains(&action) => {
                versions::handle(&self.state, host, (from, owner), action, message)
            },
            _ if setup::asks_chat(action, message) => self.sign_in_to_chat(from, action, message),
            action if setup::ACTIONS.contains(&action) => self.set_up(host, action, message),
            "favorite" => keep::favorite(&self.state, owner, message),
            "keep_app" | "drop_app" => bar::handle(&self.state, action, message),
            "keep_chat" | "keep_only" => {
                kept::handle(&self.state, host, (from, owner), action, message)
            },
            action if quick::ACTIONS.contains(&action) => {
                quick::handle(&self.state, action, message)
            },
            "close" => {
                let id = text("close").unwrap_or_default();
                self.close(host, (from, owner), id, message)
            },
            "auto" => {
                let view = (host.origin(), from.to_owned());
                self.set_auto(view, text("chat").unwrap_or_default(), message)
            },
            _ => {
                let id = commands::chat_of(action, message).unwrap_or_default();
                // A prompt without a context of its own takes its start's;
                // a slash command takes none.
                let slash = text("prompt").is_some_and(bang::is_slash_command);
                let prompts = action == "prompt" && !slash;
                let own = match action {
                    "prompt" if !slash => commands::context_of(message),
                    _ => Ok(None),
                };
                let ran = prompts.then(|| self.untold_runs(id)).flatten();
                let context = own.map(|own| {
                    if !prompts {
                        return own;
                    }
                    let context = own.or_else(|| self.start_context(owner, id));
                    let context = self.with_words(id, context);
                    match (context, &ran) {
                        (Some(context), Some((said, _))) => Some(format!("{context}\n\n{said}")),
                        (context, ran) => context.or_else(|| ran.as_ref().map(|ran| ran.0.clone())),
                    }
                });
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
                        if let (Ok(_), Some((_, last))) = (&sent, ran)
                            && let Some(chat) = lock(&self.state).chat_mut(id)
                        {
                            chat.ran.told(last);
                        }
                        sent
                    },
                    Err(error) => Err(error),
                }
            },
        };
        Some((action, result))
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
        send_command(&mut lock(&self.state), from, id, command, (reply, action))
    }

    /// Passes one of [`setup`]'s messages about signing in on to a chat.
    fn sign_in_to_chat(
        &self,
        from: &str,
        action: &'static str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let id = commands::chat_of(action, message).unwrap_or_default();
        let mut state = lock(&self.state);
        let prompt = state.chat(id).and_then(|chat| chat.transcript.as_ref());
        let asked = setup::commands(
            action,
            message,
            prompt.and_then(|transcript| transcript.auth.as_ref()),
        )?;
        let reply = message.get("id").cloned().unwrap_or_else(|| json!(action));
        for command in asked {
            send_command(&mut state, from, id, command, (reply.clone(), action))?;
        }
        Ok(None)
    }

    /// `context`, after the words the app has for new chats while `id` is one.
    fn with_words(&self, id: &str, context: Option<String>) -> Option<String> {
        // They are of the app's own tools, which an agent elsewhere has not.
        let fresh = lock(&self.state)
            .chat(id)
            .is_some_and(|chat| chat.fresh && chat.host.is_none());
        let words = fresh.then(moonframe_providers::mcp::words).flatten();
        match (words, context) {
            (Some(words), Some(context)) => Some(format!("{context}\n\n{words}")),
            (words, context) => words.or(context),
        }
    }

    /// The context `start` gave chat `id`, while its first prompt is unsent.
    fn start_context(&self, owner: &str, id: &str) -> Option<String> {
        let state = lock(&self.state);
        state
            .chat(id)
            .filter(|chat| chat.owner == owner)
            .and_then(|chat| chat.context.clone())
    }
}

/// Sends `command` as [`Chats::command`] does.
fn send_command(
    state: &mut State,
    from: &str,
    id: &str,
    command: Command,
    (reply, action): (Value, &'static str),
) -> Result<Option<Value>, String> {
    let (command, answered) = auto::mark(state, id, command);
    let suggests = state.suggests;
    let waits = hold::waits(state, id, &command);
    let restarts = state.chat(id).is_some_and(Chat::restarts);
    let chat = state
        .chat_mut(id)
        .filter(|chat| chat.owner == owner(from))
        .ok_or_else(|| "no such chat".to_owned())?;
    let command_id = CommandId::random();
    let prompts = matches!(
        &command,
        Command::Prompt { text, .. } if !bang::is_slash_command(text)
    );
    let uploads = chat.uploads(&command);
    match chat.writer.as_mut() {
        Some(writer) if !uploads && !waits && chat.held.is_empty() => {
            if !link::command(writer, command_id, command, suggests) {
                return Err("the chat's program did not take it".to_owned());
            }
        },
        None if !restarts && !matches!(chat.phase, Phase::Starting | Phase::Reconnecting) => {
            return Err("the chat is not running".to_owned());
        },
        _ => {
            let kept = if uploads {
                chat.upload(command_id, command)
            } else {
                chat.hold(command_id, command)
            };
            if !kept {
                return Err("the chat is not ready yet".to_owned());
            }
        },
    }
    // The start's context belongs to the first prompt sent, even one that
    // brought its own instead.
    if prompts {
        chat.context = None;
        chat.fresh = false;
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

/// Ends a chat's program, when it is still the one the chat started. It waits
/// on other programs: `chat` is out of the state, and that unlocked.
fn end_chat(chat: &mut Chat) {
    if let Some(writer) = chat.writer.take() {
        writer.close();
    }
    let here = chat.endpoint.as_ref().filter(|_| chat.host.is_none());
    let alive = here.is_some_and(program::alive);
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
