//! One agent started ahead. As a view shows an empty chat, it sends `{ warm =
//! "<agent>", .. }`, and the chat program, its agent and the agent's session
//! start while the user writes. The next `start` that asks for the same agent,
//! folder and settings takes that chat, so its first prompt goes out at once;
//! any other starts one of its own, as if there were none.
//!
//! No mod sees the chat until then, and nothing is sent to its agent. One
//! nobody takes is ended after [`WARM_FOR`], or as the app quits; the next
//! launch ends what a crash left.

use {
    crate::{
        Chat, Chats, Phase, State, end_chat, lock, now_ms, place, program, recording, start::Ask,
    },
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{path::PathBuf, thread::JoinHandle},
};

/// How long it waits for a prompt, since it was last asked for: an app left
/// open keeps no agent running.
const WARM_FOR: u64 = 10 * 60 * 1000;

pub(crate) struct Warm {
    pub(crate) chat: Chat,
    /// The folder, as the message named it.
    cwd: Option<String>,
    /// When it was last asked for (Unix ms).
    asked: u64,
    /// Its program, from the moment it runs: a crash may come before it is
    /// known where it listens.
    pub(crate) process: Option<program::Process>,
    /// The thread that starts its program.
    pub(crate) starting: Option<JoinHandle<()>>,
    /// The user's variables it was started with ([`moonframe_env::generation`]):
    /// a chat taken after they changed starts afresh, with the new ones.
    env: u64,
    /// The tools it was offered ([`moonframe_providers::mcp::generation`]):
    /// so does one taken after a plugin came or went.
    offer: u64,
}

impl Warm {
    /// One whose program `starting` still starts.
    #[cfg(all(test, unix))]
    pub(crate) fn on_its_way(chat: Chat, starting: JoinHandle<()>) -> Self {
        Self {
            chat,
            cwd: None,
            asked: 0,
            process: None,
            starting: Some(starting),
            env: 0,
            offer: 0,
        }
    }

    fn runs(&self) -> bool {
        !matches!(self.chat.phase, Phase::Ended(_) | Phase::Failed(_))
    }

    fn fits(&self, owner: &str, ask: &Ask) -> bool {
        self.runs()
            && self.chat.owner == owner
            // Its folder may be gone since.
            && PathBuf::from(&self.chat.cwd).is_dir()
            && self.chat.agent == ask.agent
            && self.chat.settings == ask.settings
            && self.cwd == ask.cwd
            && self.env == moonframe_env::generation()
            && self.offer == moonframe_providers::mcp::generation()
    }

    /// What the next launch needs to end it, should this one not.
    pub(crate) fn record(&self) -> Value {
        json!({
            "pid": self.process.as_ref().map(|process| process.pid),
            "born": self.process.as_ref().map(|process| &process.born),
            "folder": self.folder(),
        })
    }

    /// The folder that was made for it alone.
    fn folder(&self) -> Option<&str> {
        self.cwd.as_deref().and_then(place::numbered)?;
        Some(&self.chat.cwd)
    }

    /// Ends it, waiting for a program still on its way, which ends as its
    /// chat is no longer there. It must be out of the state, and that unlocked.
    pub(crate) fn end(mut self) {
        end_chat(&mut self.chat);
        if let Some(starting) = self.starting.take() {
            let _ = starting.join();
        }
        if let Some(folder) = self.folder() {
            // Only while empty: nothing was asked of its agent.
            let _ = std::fs::remove_dir(folder);
        }
    }
}

/// Ends what an app that did not quit cleanly left, as [`Warm::record`] has it.
pub(crate) fn end_left(left: &Value) {
    let pid = left
        .get("pid")
        .and_then(Value::as_u64)
        .and_then(|pid| u32::try_from(pid).ok());
    // The number may be another process's by now.
    if let Some(pid) = pid
        && let Some(running) = program::Process::of(pid)
        && left.get("born").and_then(Value::as_str) == Some(&running.born)
    {
        program::end(pid);
    }
    if let Some(folder) = left.get("folder").and_then(Value::as_str) {
        let _ = std::fs::remove_dir(folder);
    }
}

impl State {
    pub(crate) fn is_warm(&self, id: &str) -> bool {
        self.warm.as_ref().is_some_and(|warm| warm.chat.id == id)
    }

    /// The folder of the chat started ahead, if it is what `ask` wants.
    pub(crate) fn warm_folder(&self, owner: &str, ask: &Ask) -> Option<String> {
        let warm = self.warm.as_ref().filter(|warm| warm.fits(owner, ask))?;
        Some(warm.chat.cwd.clone())
    }

    /// The chat started ahead, if it is what `ask` wants. It is to be listed
    /// before the state is unlocked.
    pub(crate) fn take_warm(&mut self, owner: &str, ask: &Ask) -> Option<Chat> {
        let warm = self.warm.take_if(|warm| warm.fits(owner, ask))?;
        Some(Chat {
            created: now_ms(),
            ..warm.chat
        })
    }
}

impl Chats {
    /// Starts the chat `message` asks for ahead of its first prompt, unless
    /// it already is.
    pub(crate) fn warm(
        &mut self,
        host: &Handle,
        owner: &str,
        message: &Value,
    ) -> Result<(), String> {
        let ask = self.ask(message, "warm")?;
        // The selected endpoint or its authorization can change while the
        // user types. Resolve the built-in agent only when they send.
        if self.program.is_none()
            || ask.host.is_some()
            || ask.agent == recording::AGENT
            || ask.agent == "moltis"
        {
            return Ok(());
        }
        let stale = {
            let mut state = lock(&self.state);
            if let Some(warm) = state.warm.as_mut().filter(|warm| warm.fits(owner, &ask)) {
                warm.asked = now_ms();
                return Ok(());
            }
            state.warm.take()
        };
        if let Some(stale) = stale {
            #[cfg(unix)]
            let id = stale.chat.id.clone();
            stale.end();
            #[cfg(unix)]
            if let Some(b) = &self.scheduler {
                b.forget(&id)
            }
        }
        let chat = self.new_chat(owner, &ask)?;
        let numbered = ask.cwd.as_deref().and_then(place::numbered).is_some();
        let (id, cwd) = (chat.id.clone(), PathBuf::from(&chat.cwd));
        {
            let mut state = lock(&self.state);
            state.warm = Some(Warm {
                chat,
                cwd: ask.cwd,
                asked: now_ms(),
                process: None,
                starting: None,
                env: moonframe_env::generation(),
                offer: moonframe_providers::mcp::generation(),
            });
            state.unsaved = true;
        }
        self.launch(host, &id, &ask.agent, &cwd, None, numbered);
        Ok(())
    }

    /// Ends the chat started ahead once nobody took it for long, or its
    /// program ended.
    pub(crate) fn cool(&self) {
        let cold = {
            let mut state = lock(&self.state);
            let now = now_ms();
            let cold = state
                .warm
                .take_if(|warm| !warm.runs() || now.saturating_sub(warm.asked) >= WARM_FOR);
            state.unsaved |= cold.is_some();
            cold
        };
        if let Some(cold) = cold {
            #[cfg(unix)]
            let id = cold.chat.id.clone();
            cold.end();
            #[cfg(unix)]
            if let Some(b) = &self.scheduler {
                b.forget(&id)
            }
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
