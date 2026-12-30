//! Tools of this computer for an agent on another: `look` at the chat's own
//! window, and `list_folder` and `read_file` in folders the user picked for
//! that chat. None of those writes or runs anything. With them come the tools
//! of plugins that say so (`elsewhere`), as `<mod>__<tool>`: what one of them
//! does is the plugin's. `{ tools = chat, .. }` with
//!
//! - `on = bool` turns them on or off for that chat. They are off until the
//!   user does; an agent already running starts again on its session to get
//!   them, once its turn is done;
//! - `add_folder = path` and `drop_folder = name`: what it may read;
//! - `call = id, answer = "once" | "always" | "no"` answers a call. `"always"`
//!   allows that tool from then on in that chat; `forget = tool` takes it back.
//!
//! A chat's `host.tools` is `{ on, busy?, error?, folders = { { name, path } },
//! allowed = { tool }, asks = { { id, tool, path?, words? } } }`.
//!
//! The agent gets an MCP server that is a script beside it (`tools/serve.sh`).
//! This app reads its calls and writes the answers over one more channel of the
//! login it has there: that computer opens no connection to this one, and no
//! port is open on either. That computer is not trusted with who asks: whatever
//! runs there as the same user could write a call. So every call is asked here,
//! by the app itself and not the agent, with the real path; it is only taken
//! while the chat's agent works on a prompt; and a folder's outside is never
//! reached, asked or not.

// keep-sorted start
mod call;
mod exact;
mod files;
mod line;
mod scripts;
// keep-sorted end

pub(super) use scripts::{gave, offer};
use {
    crate::{Chat, Chats, Phase, Shared, State, lock, send},
    call::{Call, Stands, Tool, Want},
    files::Folder,
    herdr_chat_protocol::Status,
    line::Line,
    moonframe_providers::{Handle, mcp::elsewhere, owner},
    serde_json::{Value, json},
    std::{
        path::{Path, PathBuf},
        sync::Arc,
        thread,
        time::{Duration, Instant},
    },
};

/// The most calls of a chat that wait at once.
const MAX_CALLS: usize = 8;
/// How long the user has to answer. The server there gives up a minute later.
const ANSWERS: Duration = Duration::from_secs(10 * 60);
/// How long a call may be here before the turn it belongs to is known.
const SETTLES: Duration = Duration::from_secs(3);
/// How long after a connection failed another is made, doubled each time, and
/// at most.
const FIRST: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(60);
/// The most chats on one computer with the tools: each has a channel, and a
/// login takes about ten.
const MAX_CHATS: usize = 4;

/// The tools of one chat.
#[derive(Debug, Default)]
pub(crate) struct Tools {
    on: bool,
    /// The agent that runs was started with them.
    given: bool,
    /// The agent is being ended, to start again with them.
    restarts: Restarts,
    error: Option<String>,
    folders: Vec<Folder>,
    allowed: Vec<Tool>,
    calls: Vec<Call>,
    /// The number of the last call.
    count: u64,
    line: Connection,
    /// The number of the last connection made: what an older one still says of
    /// itself is no longer true.
    attempt: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Restarts {
    // keep-sorted start
    /// Its program is being ended.
    Ending,
    #[default]
    No,
    /// To be started again as soon as it is seen to have ended.
    Starting,
    // keep-sorted end
}

#[derive(Debug, Default)]
enum Connection {
    // keep-sorted start
    /// To be tried again then, after a wait that long the next time.
    Failed(Instant, Duration),
    #[default]
    None,
    Opening(Duration),
    Up(Line),
    // keep-sorted end
}

impl Tools {
    /// As the chats' records have it; none for a chat that never had any.
    pub(super) fn record(&self) -> Option<Value> {
        if !self.on && !self.given && self.folders.is_empty() && self.allowed.is_empty() {
            return None;
        }
        let folders: Vec<_> = self.folders.iter().map(Folder::record).collect();
        Some(json!({
            "on": self.on, "given": self.given, "folders": folders, "allowed": self.allowed(),
        }))
    }

    /// From [`Self::record`].
    pub(super) fn restore(record: &Value) -> Self {
        let on = |key: &str| record[key] == json!(true);
        let texts = |key: &str| {
            let list = record[key].as_array().into_iter().flatten();
            list.filter_map(Value::as_str)
        };
        let folders = record["folders"].as_array().into_iter().flatten();
        let folders = folders.filter_map(Folder::restore).collect();
        Self {
            on: on("on"),
            given: on("given"),
            folders,
            allowed: texts("allowed").filter_map(Tool::named).collect(),
            ..Self::default()
        }
    }

    pub(super) fn shared(&self, working: bool) -> Value {
        let folders = self.folders.iter();
        let folders: Vec<Value> = folders
            .map(|folder| json!({ "name": folder.name, "path": folder.path }))
            .collect();
        let asks = self.calls.iter();
        let asks = asks.filter(|call| {
            self.on
                && working
                && call.stands == Stands::Waiting
                && !call.once
                && !self.allowed.contains(&call.want.tool())
                && !call.want.too_long()
        });
        json!({
            "on": self.on, "busy": self.restarts != Restarts::No, "error": self.error,
            "folders": folders, "allowed": self.allowed(),
            "asks": asks.map(Call::shared).collect::<Vec<_>>(),
        })
    }

    fn allowed(&self) -> Vec<&str> {
        self.allowed.iter().map(|tool| tool.name()).collect()
    }

    pub(super) fn is_on(&self) -> bool {
        self.on
    }

    /// The agent was started, with them where `given`; `asked` says whether it
    /// was to get them.
    pub(super) fn started(&mut self, asked: bool, given: bool) {
        self.over();
        self.given = given;
        self.restarts = Restarts::No;
        if asked && !given {
            self.on = false;
            self.error = Some("Its Sheprd can't give an agent tools. Update it there.".to_owned());
        }
    }

    fn turn_off(&mut self) {
        self.on = false;
        self.calls.clear();
        if let Connection::Up(line) = std::mem::take(&mut self.line) {
            line.send("off".to_owned());
        }
    }

    /// Lets go of the connection: the app closes, or the computer slept.
    pub(super) fn hang_up(&mut self) {
        self.line = Connection::None;
    }

    /// The agent's program ended, and what it had of them with it: the folder
    /// the connection reads is made anew as it starts again.
    fn over(&mut self) {
        self.calls.clear();
        self.hang_up();
    }

    /// What is to be done now for a chat that is live and, `working`, in a
    /// turn: calls to run come back, answers go out.
    fn turn(&mut self, working: bool) -> Vec<(u64, Want)> {
        let mut run = Vec::new();
        for call in &mut self.calls {
            if call.stands != Stands::Waiting {
                continue;
            }
            if call.since.elapsed() > ANSWERS {
                call.done(Err("The person did not answer.".to_owned()));
            } else if working && (call.once || self.allowed.contains(&call.want.tool())) {
                call.stands = Stands::Running;
                run.push((call.id, call.want.clone()));
            } else if !call.once
                && !self.allowed.contains(&call.want.tool())
                && call.want.too_long()
            {
                let why = "Too long to show the user for approval: pass shorter arguments.";
                call.done(Err(why.to_owned()));
            } else if !working && call.since.elapsed() > SETTLES {
                let why = "These tools only answer while you work on something they asked.";
                call.done(Err(why.to_owned()));
            }
        }
        if let Connection::Up(line) = &self.line {
            self.calls.retain(|call| match &call.stands {
                Stands::Done(answer) => !line.send(format!("answer {} {answer}", call.name)),
                _ => true,
            });
        }
        run
    }
}

impl Chat {
    /// Its program is being ended, to start again with tools: all that is sent
    /// waits for the next one.
    pub(crate) fn restarts(&self) -> bool {
        let host = self.host.as_ref();
        host.is_some_and(|host| host.tools.restarts != Restarts::No)
    }
}

fn home() -> Option<PathBuf> {
    moonframe_providers::program::home()
}

pub(super) fn working(chat: &Chat) -> bool {
    let transcript = chat.transcript.as_ref();
    chat.phase == Phase::Live && transcript.is_some_and(|told| told.status == Status::Working)
}

/// Which chat a call of `chat`'s agent is from, for the plugin it calls.
fn from(chat: &Chat) -> elsewhere::From {
    let place = super::Place::of(&chat.cwd);
    let window = place
        .as_ref()
        .map(super::Place::window)
        .filter(|window| window.starts_with("window-"))
        .map_or_else(|| format!("chat:{}", chat.id), str::to_owned);
    elsewhere::From {
        window,
        host: chat
            .host
            .as_ref()
            .map_or_else(String::new, |host| host.name.clone()),
    }
}

fn tools<'a>(state: &'a mut State, id: &str) -> Option<&'a mut Tools> {
    let host = state.chat_mut(id)?.host.as_mut()?;
    Some(&mut host.tools)
}

/// The connection `attempt` of chat `id` is there; false when it is wanted no
/// more.
fn opened(state: &mut State, id: &str, attempt: u64, line: Line) -> bool {
    if state.detached {
        return false;
    }
    let Some(tools) = tools(state, id).filter(|tools| tools.on && tools.attempt == attempt) else {
        return false;
    };
    // Let go of while it was made.
    if !matches!(tools.line, Connection::Opening(_)) {
        return false;
    }
    tools.line = Connection::Up(line);
    true
}

/// The connection `attempt` of chat `id` ended, or could not be made.
fn ended(state: &mut State, id: &str, attempt: u64) {
    let Some(tools) = tools(state, id).filter(|tools| tools.attempt == attempt) else {
        return;
    };
    let wait = match &tools.line {
        Connection::Opening(wait) => *wait,
        Connection::Up(_) => FIRST,
        // Let go of, and maybe being made anew.
        Connection::None | Connection::Failed(..) => return,
    };
    tools.line = Connection::Failed(Instant::now() + wait, (wait * 2).min(LONGEST));
}

/// `said` came over the connection of chat `id`.
fn heard(shared: &Shared, id: &str, said: &str) {
    let Some((name, request)) = said
        .strip_prefix("call ")
        .and_then(|call| call.split_once(' '))
    else {
        return;
    };
    let plain = |c: char| c.is_ascii_digit() || c == '-';
    if name.is_empty() || name.len() > 40 || !name.chars().all(plain) {
        return;
    }
    let folders = {
        let mut state = lock(shared);
        let Some(tools) = tools(&mut state, id).filter(|tools| tools.on) else {
            return;
        };
        tools.folders.clone()
    };
    // It looks at files, so not under the lock.
    let Some(mut call) = Call::read((0, name), request, &folders, elsewhere::tools) else {
        return;
    };
    let mut state = lock(shared);
    let Some(tools) = tools(&mut state, id).filter(|tools| tools.on) else {
        return;
    };
    if let Connection::Up(line) = &tools.line {
        line.send(format!("heard {name}"));
    }
    // One it already has, told again on a new connection.
    if tools.calls.iter().any(|had| had.name == name) {
        return;
    }
    if tools.calls.len() >= 2 * MAX_CALLS {
        return;
    }
    if tools.calls.len() >= MAX_CALLS {
        call.done(Err(
            "Too many calls at once: wait for their answers.".to_owned()
        ));
    } else if call.stands == Stands::Waiting
        && !call.once
        && !tools.allowed.contains(&call.want.tool())
        && call.want.too_long()
    {
        call.done(Err(
            "Too long to show the user for approval: pass shorter arguments.".to_owned(),
        ));
    }
    tools.count += 1;
    call.id = tools.count;
    tools.calls.push(call);
    state.touch(id);
}

/// Does what call `call` of chat `id` wants, on a thread.
fn run(shared: &Shared, host: &Handle, id: String, call: u64, want: Want) {
    let (worker, wakes) = (Arc::clone(shared), host.clone());
    let spawned = thread::Builder::new()
        .name("chat-tool".to_owned())
        .spawn(move || {
            let found = {
                let mut state = lock(&worker);
                let chat = state.chat(&id);
                let from = chat.map(from);
                let shown = chat.and_then(|chat| chat.host.as_ref());
                let shown = shown.and_then(|host| host.shown.clone());
                tools(&mut state, &id)
                    .filter(|tools| tools.on)
                    .and_then(|tools| {
                        let asked = tools.calls.iter().find(|had| had.id == call)?;
                        Some((asked.params.clone(), tools.folders.clone(), shown, from?))
                    })
            };
            let Some((params, folders, shown, from)) = found else {
                return;
            };
            // What a path leads to, and what is shared, may have changed since
            // the user was asked.
            let result = match Want::of(&params, &folders) {
                Ok(now) if now == want => want.answer(&folders, shown.as_deref(), &from),
                Ok(_) => Err("That changed while they were asked. Ask again.".to_owned()),
                Err(why) => Err(why),
            };
            let mut state = lock(&worker);
            if let Some(tools) = tools(&mut state, &id)
                && let Some(asked) = tools.calls.iter_mut().find(|had| had.id == call)
            {
                asked.done(result);
            }
            drop(state);
            wakes.wake();
        });
    if let Err(error) = spawned {
        tracing::warn!("chat: a tool is not run: {error}");
    }
}

/// Ends the program of chat `id`, on a thread, for it to start with the tools.
fn restart(shared: &Shared, host: &Handle, id: &str) {
    let (worker, wakes, chat) = (Arc::clone(shared), host.clone(), id.to_owned());
    let spawned = thread::Builder::new()
        .name("chat-tools-on".to_owned())
        .spawn(move || {
            let goal = super::attach::goal(&lock(&worker), &chat);
            let ended = match &goal {
                Some(goal) => goal
                    .hosts
                    .machine(&goal.host)
                    .and_then(|machine| machine.run(&super::scripts::end(&goal.place), 1024))
                    .map_err(|fault| fault.told(&goal.name)),
                None => Err("where it works on its computer is not known".to_owned()),
            };
            after_end(&mut lock(&worker), &chat, ended.map(|_| ()));
            wakes.wake();
        });
    if spawned.is_err()
        && let Some(tools) = tools(&mut lock(shared), id)
    {
        (tools.restarts, tools.on) = (Restarts::No, false);
    }
}

/// After the program of chat `id` was told to end, for it to start again.
fn after_end(state: &mut State, id: &str, ended: Result<(), String>) {
    let over = |chat: &Chat| matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_));
    // It may have ended though the answer that says so was lost.
    let over = state.chat(id).is_some_and(over);
    let Some(tools) = tools(state, id).filter(|tools| tools.restarts == Restarts::Ending) else {
        return;
    };
    match ended {
        Err(why) if !over => {
            tools.restarts = Restarts::No;
            tools.on = false;
            tools.error = Some(why);
        },
        _ => tools.restarts = Restarts::Starting,
    }
    state.unsaved = true;
    state.touch(id);
}

impl Chats {
    /// Answers `{ tools = chat, .. }`, which `owner` sent.
    pub(crate) fn set_tools(
        &self,
        host: &Handle,
        (from, owner): (&str, &str),
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let id = message["tools"].as_str().unwrap_or_default();
        if let Some(path) = message["add_folder"].as_str() {
            let reply = message.get("id").cloned();
            let reply = reply.unwrap_or_else(|| json!("tools"));
            share(&self.state, host, (from, id), Path::new(path), reply)?;
            return Ok(None);
        }
        let mut state = lock(&self.state);
        let chat = state.chat(id).filter(|chat| chat.owner == owner);
        let there = chat.and_then(|chat| Some((chat, chat.host.as_ref()?)));
        let (chat, on) = there.ok_or("no such chat on another computer")?;
        let refused = (message["on"] == json!(true)).then(|| refused(&state, chat, on));
        let runs = matches!(chat.phase, Phase::Live | Phase::Reconnecting);
        let tools = tools(&mut state, id).ok_or("no such chat")?;
        tools.error = None;
        let mut again = false;
        match refused {
            Some(Some(why)) => return Err(why),
            Some(None) => {
                again = !tools.given && runs && !tools.on;
                tools.on = true;
                if again {
                    tools.restarts = Restarts::Ending;
                }
            },
            None if message["on"] == json!(false) => tools.turn_off(),
            None => tools.change(message)?,
        }
        state.unsaved = true;
        state.touch(id);
        drop(state);
        if again {
            restart(&self.state, host, id);
        }
        host.wake();
        Ok(Some(json!({ "chat": id })))
    }

    /// Makes the connections that are wanted, runs what the user allowed, and
    /// starts agents again that are to get the tools.
    pub(super) fn tick_tools(&mut self, host: &Handle) {
        let (mut opens, mut runs, mut starts) = (Vec::new(), Vec::new(), Vec::new());
        {
            let mut state = lock(&self.state);
            for chat in &mut state.chats {
                let (live, works) = (chat.phase == Phase::Live, working(chat));
                let over = matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_));
                let Some(tools) = chat.host.as_mut().map(|host| &mut host.tools) else {
                    continue;
                };
                if over && tools.restarts == Restarts::Starting {
                    // What was sent meanwhile now waits as for any that starts.
                    tools.restarts = Restarts::No;
                    starts.push((chat.owner.clone(), chat.id.clone()));
                    continue;
                }
                if over {
                    tools.over();
                }
                if !live || !tools.on || !tools.given {
                    continue;
                }
                let wait = match tools.line {
                    Connection::None => Some(FIRST),
                    Connection::Failed(at, wait) if at <= Instant::now() => Some(wait),
                    _ => None,
                };
                if let Some(wait) = wait {
                    tools.line = Connection::Opening(wait);
                    tools.attempt += 1;
                    opens.push((chat.id.clone(), tools.attempt));
                }
                let run = tools.turn(works).into_iter();
                runs.extend(run.map(|(call, want)| (chat.id.clone(), call, want)));
            }
        }
        for (id, attempt) in opens {
            line::open(&self.state, host, &id, attempt);
        }
        for (id, call, want) in runs {
            run(&self.state, host, id, call, want);
        }
        for (owner, id) in starts {
            let resumed = self.resume(host, &owner, &id);
            let mut state = lock(&self.state);
            let (Some(chat), Err(error)) = (state.chat_mut(&id), resumed) else {
                continue;
            };
            if let Some(on) = &mut chat.host {
                on.tools.error = Some(error.clone());
            }
            chat.drop_waiting();
            state.settle(host, &id, &error);
        }
    }
}

/// Shares the folder at `path` with the chat `id` of who sent `reply`, once a
/// thread looked at where it is: its disk may be slow, or gone.
fn share(
    shared: &Shared,
    host: &Handle,
    (from, id): (&str, &str),
    path: &Path,
    reply: Value,
) -> Result<(), String> {
    let (worker, host, path) = (Arc::clone(shared), host.clone(), path.to_owned());
    let (from, id) = (from.to_owned(), id.to_owned());
    let add = move || {
        let picked = files::pick(&path, home().as_deref());
        let mut state = lock(&worker);
        if state.detached {
            return;
        }
        let ours = state
            .chat(&id)
            .is_some_and(|chat| chat.owner == owner(&from));
        let tools = tools(&mut state, &id).filter(|_| ours);
        let result = tools
            .ok_or_else(|| "no such chat on another computer".to_owned())
            .and_then(|tools| files::add(&mut tools.folders, picked?));
        if result.is_ok() {
            state.unsaved = true;
            state.touch(&id);
        }
        drop(state);
        let mut answer = json!({ "action": "tools", "chat": id, "ok": result.is_ok(),
            "reply": reply });
        if let Err(error) = result {
            answer["error"] = json!(error);
        }
        send(&host, &from, &answer);
        host.wake();
    };
    let spawned = thread::Builder::new()
        .name("chat-folder".to_owned())
        .spawn(add);
    spawned.map(|_| ()).map_err(|error| error.to_string())
}

/// Why the tools of `chat`, on the computer `on`, can't be turned on now.
fn refused(state: &State, chat: &Chat, on: &super::Host) -> Option<String> {
    if on.tools.on {
        return None;
    }
    if chat.agent == "pi" {
        return Some("Pi takes no tools from an app.".to_owned());
    }
    let others = state.chats.iter().filter(|other| {
        let host = other.host.as_ref();
        other.id != chat.id && host.is_some_and(|host| host.id == on.id && host.tools.on)
    });
    if others.count() >= MAX_CHATS {
        return Some(format!(
            "{MAX_CHATS} chats on {} have them: turn them off in one first.",
            on.name
        ));
    }
    if on.tools.given {
        return None;
    }
    let known = super::Place::of(&chat.cwd).is_some_and(|place| place.base().is_some());
    if !known || chat.session.is_none() || chat.phase == Phase::Starting {
        return Some("Send a first message, then turn them on.".to_owned());
    }
    if on.away.is_some() || chat.phase == Phase::Reconnecting {
        return Some(format!("{} can't be reached now.", on.name));
    }
    // Its agent starts again to get them.
    let background = chat.transcript.as_ref();
    let background =
        background.is_some_and(|told| told.activities.iter().any(|one| one.is_running()));
    let sent = state.pending.values();
    let sent = sent.filter(|sent| sent.chat == chat.id && sent.action == "prompt");
    if working(chat) || background || chat.waiting() > 0 || sent.count() > 0 {
        return Some("Its agent is at work: turn them on once it is done.".to_owned());
    }
    None
}

impl Tools {
    /// What else `{ tools = .. }` may say.
    fn change(&mut self, message: &Value) -> Result<(), String> {
        let text = |key: &str| message[key].as_str();
        if let Some(name) = text("drop_folder") {
            self.folders.retain(|folder| folder.name != name);
            return Ok(());
        }
        if let Some(name) = text("forget") {
            self.allowed.retain(|tool| tool.name() != name);
            return Ok(());
        }
        let id = message["call"].as_u64();
        let call = self.calls.iter_mut();
        let call = call
            .filter(|call| self.on && call.stands == Stands::Waiting)
            .find(|call| Some(call.id) == id)
            .ok_or("it is no longer asked")?;
        let tool = call.want.tool();
        match text("answer") {
            Some("no") => call.done(Err("The person said no.".to_owned())),
            // It runs at the next tick, as those of an allowed tool do.
            Some("always") => {
                if !self.allowed.contains(&tool) {
                    self.allowed.push(tool);
                }
            },
            Some("once") => call.once = true,
            _ => return Err("`answer` is once, always or no".to_owned()),
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
