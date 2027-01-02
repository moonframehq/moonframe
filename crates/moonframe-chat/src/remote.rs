//! Chats whose agent runs on another of the user's computers. `{ start = ..,
//! host = "<id>" }` starts one there, `{ look_host = true }` reads which
//! computers there are, and `{ look_host = "<id>" }` asks one for its agents.
//!
//! The computers are those saved in Sheprd, and what `[settings] machines =
//! [{ id, name, command }]` adds: a command that runs a script it is given as
//! one more argument, as `["ssh", "box"]` does. Sheprd's chat program has to be
//! there already; nothing is installed.
//!
//! The chat program there outlives the connection, as one here outlives the
//! app. A connection that drops is tried again, after a second at first and at
//! most a minute, and at once when the computer wakes or the user opens the
//! chat (`focus` with `wake`). A host that refuses the sign-in is left alone
//! until the user does that. Meanwhile the chat is `"reconnecting"` and says
//! why (`host.away`), and what was said stays readable.
//!
//! A host is trusted less than an agent here. Its window is read by this
//! computer, never written by that one (see [`window`]), and runs confined. The
//! agent gets none of the app's accounts or memories, and none of its tools but
//! the few of [`tools`], where the user turned those on for that chat. What a transcript
//! from there names is never read here: a path in it is one of that computer.

// keep-sorted start
mod attach;
mod edits;
mod ending;
mod files;
mod hosts;
mod mux;
mod run;
mod scripts;
mod shell;
mod tools;
mod window;
mod worker;
// keep-sorted end

pub(crate) use {
    attach::attach,
    ending::{Leaving, go_on},
    run::command,
    scripts::Place,
    worker::Worker,
};

#[cfg(unix)]
pub(crate) use scripts::probe;

use {
    crate::{Chat, Chats, Phase, State, lock, place, start::Ask},
    herdr_chat_protocol::{EndpointId, PermissionId},
    hosts::Hosts,
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        path::PathBuf,
        sync::{Arc, Condvar, Mutex, PoisonError},
        thread,
        time::{Duration, Instant, SystemTime},
    },
};

/// How much further than the app's own clock the time of day has to move for
/// the computer to have slept.
const SLEPT: Duration = Duration::from_secs(5);

/// The computer a chat's agent runs on, when it is another.
#[derive(Debug, Default)]
pub(crate) struct Host {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) worker: Option<Worker>,
    /// Why it can't be reached now, for the user.
    pub(crate) away: Option<String>,
    /// It waits for the user before it is tried again.
    refused: bool,
    /// It was heard from on the connection there is now, or was last.
    heard: bool,
    /// The mod of the chat's window.
    pub(crate) shown: Option<String>,
    pulled: window::Pulled,
    uploads: files::Uploads,
    /// The edits its agent asked for that were looked at there.
    looked: Vec<PermissionId>,
    /// This computer's, for its agent.
    tools: tools::Tools,
}

impl Host {
    pub(crate) fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            ..Self::default()
        }
    }

    /// `context` as an agent there gets it: `{machine}` is the computer's name,
    /// the user's own words, kept to one line and out of any quotes.
    pub(crate) fn named(&self, context: &str) -> String {
        let name = self.name.replace(|c: char| c.is_control() || c == '"', " ");
        let mut brief = context.replace("{machine}", &name);
        if let Some(worker) = &self.worker {
            brief.push_str(&format!(
                "\nOnly simple-worker's worker_exec runs on worker {}. Your normal tools run on the chat host. If worker_exec fails, report it without retrying or substituting another tool.",
                worker.id()
            ));
        }
        brief
    }

    /// As the chats' records have it.
    pub(crate) fn record(&self) -> Value {
        let mut record = json!({ "id": self.id, "name": self.name });
        if let Some(worker) = &self.worker {
            record["worker"] = json!(worker.id());
        }
        if let Some(tools) = self.tools.record() {
            record["tools"] = tools;
        }
        record
    }

    /// From [`Self::record`].
    pub(crate) fn restore(record: &Value) -> Option<Self> {
        let text = |key: &str| Some(record.get(key)?.as_str()?.to_owned());
        Some(Self {
            worker: match record.get("worker") {
                Some(value) => Some(Worker::parse(value.as_str()?).ok()?),
                None => None,
            },
            tools: tools::Tools::restore(&record["tools"]),
            ..Self::new(text("id")?, text("name")?)
        })
    }

    /// As `app.chat.chats` shares it; `working` while its agent is in a turn.
    fn shared(&self, working: bool) -> Value {
        json!({
            "id": self.id, "name": self.name, "away": self.away, "mod": self.shown,
            "tools": self.tools.shared(working), "worker": self.worker.as_ref().map(Worker::id),
        })
    }
}

impl Chat {
    /// The computer it runs on, as `app.chat.chats` shares it.
    pub(crate) fn shared_host(&self) -> Option<Value> {
        let host = self.host.as_ref()?;
        Some(host.shared(tools::working(self)))
    }

    /// The chat's program was heard from.
    pub(crate) fn reached(&mut self) {
        self.phase = Phase::Live;
        if let Some(host) = &mut self.host {
            host.away = None;
            host.refused = false;
            if !std::mem::replace(&mut host.heard, true) {
                host.pulled.again();
                host.uploads.again();
                host.looked.clear();
            }
        }
    }

    /// The folder here that has the chat's window: the one it works in, or for
    /// a chat on another computer the one its window was read into. Its own
    /// `cwd` names a place there.
    pub(crate) fn window_here(&self) -> PathBuf {
        match self.host {
            Some(_) => window::folder(&self.cwd).unwrap_or_default(),
            None => PathBuf::from(&self.cwd),
        }
    }

    /// Shows the window that was last read from its computer, if any.
    pub(crate) fn show_kept_window(&mut self) {
        let shown = window::folder(&self.cwd).and_then(|folder| window::show(&self.id, &folder));
        if let Some(host) = &mut self.host {
            host.shown = shown;
        }
    }
}

/// What the provider keeps of other computers.
#[derive(Default)]
pub(crate) struct Remote {
    pub(crate) hosts: Hosts,
    /// Programs still to end, on computers that were away.
    pub(crate) leaving: Vec<Leaving>,
    /// A thread is at [`Self::leaving`].
    ending: bool,
    lines: Arc<mux::Lines>,
    bell: Arc<Bell>,
    /// When the clocks were last looked at.
    looked: Option<(Instant, SystemTime)>,
}

/// Wakes the threads that wait to try a computer again.
#[derive(Default)]
struct Bell {
    rung: Mutex<u64>,
    heard: Condvar,
}

impl Bell {
    fn ring(&self) {
        *self.rung.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.heard.notify_all();
    }

    fn count(&self) -> u64 {
        *self.rung.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until it rang since [`Self::count`] was `since`, at most `most`;
    /// whether it did.
    fn wait(&self, since: u64, most: Option<Duration>) -> bool {
        let rung = self.rung.lock().unwrap_or_else(PoisonError::into_inner);
        let silent = |rung: &mut u64| *rung == since;
        match most {
            Some(most) => {
                let waited = self.heard.wait_timeout_while(rung, most, silent);
                !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
            },
            None => {
                drop(self.heard.wait_while(rung, silent));
                true
            },
        }
    }
}

impl State {
    /// The app is closing: every thread that waits looks again, and no call of
    /// a tool is taken any more.
    pub(crate) fn hang_up(&mut self) {
        self.remote.bell.ring();
        self.drop_tool_lines();
    }

    fn drop_tool_lines(&mut self) {
        let hosts = self.chats.iter_mut().filter_map(|chat| chat.host.as_mut());
        hosts.for_each(|host| host.tools.hang_up());
    }

    /// The user opened chat `id`: a computer that was away is tried at once.
    pub(crate) fn reach(&mut self, id: &str) {
        let Some(host) = self.chat_mut(id).and_then(|chat| chat.host.as_mut()) else {
            return;
        };
        if host.away.is_none() {
            return;
        }
        host.refused = false;
        let id = host.id.clone();
        self.remote.lines.forget_fault(&id);
        self.remote.bell.ring();
    }
}

impl Chats {
    /// The computer that `{ start = .., host }` names, and a chat to be
    /// started there.
    pub(crate) fn chat_there(&mut self, chat: Chat, ask: &Ask, id: &str) -> Result<Chat, String> {
        let name = lock(&self.state).remote.hosts.name(id);
        let name = name.ok_or("no such computer")?;
        // Its window's number is taken here, where the window will show.
        let window = match ask.cwd.as_deref() {
            Some(cwd) if cwd.starts_with(place::USER) => {
                place::own(cwd, moonframe_providers::editable())?
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
            },
            _ => None,
        };
        // Known, and saved, before anything runs there: asking again finds the
        // same program, so none is left that nobody knows.
        let endpoint = EndpointId::random();
        let there = Place::new(&endpoint, window.as_deref().unwrap_or("work-1"));
        let cwd = there.cwd();
        if Place::of(&cwd).is_none() {
            return Err("a chat on another computer works in a folder with a number".to_owned());
        }
        Ok(Chat {
            cwd,
            endpoint: Some(endpoint),
            host: Some(Host {
                worker: ask.worker.clone(),
                ..Host::new(id.to_owned(), name)
            }),
            ..chat
        })
    }

    /// Starts chat `id` on its computer, on a thread, or finds it running
    /// there, then attaches to it.
    pub(crate) fn launch_there(&self, host: &Handle, id: &str, load: Option<String>) {
        let (shared, host, id) = (Arc::clone(&self.state), host.clone(), id.to_owned());
        let asks = self.asks;
        let spawned = thread::Builder::new()
            .name(format!("chat-{id}"))
            .spawn(move || attach::launch(&shared, &host, &id, load.as_deref(), asks));
        if let Err(error) = spawned {
            tracing::warn!("chat: cannot start a chat: {error}");
        }
    }

    /// Notices that the computer slept, windows that changed, and files to
    /// copy.
    pub(crate) fn tick_remote(&mut self, host: &Handle) {
        let mut state = lock(&self.state);
        let now = (Instant::now(), SystemTime::now());
        let last = state.remote.looked.replace(now);
        let slept = last.is_some_and(|(ran, day)| {
            let passed = now.1.duration_since(day).unwrap_or_default();
            passed.saturating_sub(now.0.duration_since(ran)) > SLEPT
        });
        if slept {
            state.remote.lines.drop_all();
            state.drop_tool_lines();
            state.remote.bell.ring();
        }
        let due: Vec<String> = state
            .chats
            .iter_mut()
            .filter(|chat| chat.host.is_some() && chat.phase == Phase::Live)
            .filter_map(|chat| window::due(chat).then(|| chat.id.clone()))
            .collect();
        let asked = edits::due(&mut state);
        drop(state);
        self.tick_uploads(host);
        for id in due {
            attach::pull(&self.state, host, id);
        }
        for (id, edit) in asked {
            edits::look(&self.state, host, id, edit);
        }
        self.tick_tools(host);
    }

    /// Answers `{ look_host = .. }`.
    pub(crate) fn look_host(&self, message: &Value) -> Result<Option<Value>, String> {
        let which = message.get("look_host").and_then(Value::as_str);
        hosts::look(&self.state, self.program.as_deref(), &self.path, which)?;
        Ok(Some(json!({})))
    }

    /// Reads the settings' computers and Sheprd's, on a thread.
    pub(crate) fn find_hosts(&mut self, settings: &Value) {
        {
            let mut state = lock(&self.state);
            state.remote.hosts = Hosts::from_settings(settings, !self.isolated);
        }
        if let Err(error) = hosts::look(&self.state, self.program.as_deref(), &self.path, None) {
            tracing::warn!("chat: other computers are not looked for: {error}");
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
