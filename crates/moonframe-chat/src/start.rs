//! What a `start` asks for, and the chat it gets: one started ahead (see
//! `warm`) that fits, else a new one.

use {
    crate::{
        Chat, Chats, State, commands, keep, lock, missing, now_ms, offers, place, recording,
        versions::Seed,
    },
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{borrow::Cow, path::Path, sync::Arc},
};

/// What `{ start = .. }` and `{ warm = .. }` ask for.
pub(crate) struct Ask {
    pub(crate) agent: String,
    /// The folder, as the message names it.
    pub(crate) cwd: Option<String>,
    /// The other computer to start it on.
    pub(crate) host: Option<String>,
    /// The settings picked, encoded.
    pub(crate) settings: Option<String>,
    context: Option<String>,
    load: Option<String>,
}

impl Chats {
    /// Reads `message`, whose `action` names the agent.
    pub(crate) fn ask(&self, message: &Value, action: &str) -> Result<Ask, String> {
        let text = |key: &str| message.get(key).and_then(Value::as_str);
        let host = text("host").filter(|host| !host.is_empty());
        let agent = match (text(action).filter(|agent| !agent.is_empty()), host) {
            (Some(agent), _) => agent.to_owned(),
            (None, None) => {
                missing::default(&self.default_agent, &lock(&self.state).agents).to_owned()
            },
            (None, Some(host)) => {
                let prefers = text("prefers").unwrap_or(&self.default_agent);
                let state = lock(&self.state);
                let there = state.remote.hosts.offers(host).iter();
                let there: Vec<String> = there.map(|offer| offer.agent.clone()).collect();
                missing::default(prefers, &there).to_owned()
            },
        };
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
        // Its own mode, now that the agent is known.
        let mut message = Cow::Borrowed(message);
        if message.get("mode").is_none()
            && let Some(mode) = message.get("modes").and_then(|modes| modes.get(&agent))
        {
            let mode = mode.clone();
            message.to_mut()["mode"] = mode;
        }
        let settings = {
            let state = lock(&self.state);
            let offers = match host {
                Some(host) => state.remote.hosts.offers(host),
                None => &state.offers,
            };
            offers::settings(&message, &agent, offers)?
        };
        Ok(Ask {
            cwd: text("cwd").map(str::to_owned),
            host: host.map(str::to_owned),
            settings,
            context: commands::context_of(&message)?,
            load: text("load").map(str::to_owned),
            agent,
        })
    }

    /// A chat as `ask` wants it, in its folder, which is made if need be.
    pub(crate) fn new_chat(&mut self, owner: &str, ask: &Ask) -> Result<Chat, String> {
        if let Some(host) = &ask.host {
            let id = self.new_id(now_ms());
            let chat = Chat::starting(id, owner.to_owned(), ask.agent.clone(), String::new());
            let chat = Chat {
                session: ask.load.clone(),
                settings: ask.settings.clone(),
                ..chat
            };
            return self.chat_there(chat, ask, host);
        }
        let cwd = match ask.cwd.as_deref() {
            Some(cwd) if cwd.starts_with(place::USER) => {
                place::own(cwd, moonframe_providers::editable())?
            },
            Some(cwd) => {
                let home = moonframe_providers::program::home();
                place::expand(cwd, home.as_deref())
            },
            None => self.cwd.clone(),
        };
        if !cwd.is_absolute() || !cwd.is_dir() {
            return Err(format!("{} is not a folder", cwd.display()));
        }
        let id = self.new_id(now_ms());
        Ok(Chat {
            session: ask.load.clone(),
            settings: ask.settings.clone(),
            ..Chat::starting(
                id,
                owner.to_owned(),
                ask.agent.clone(),
                cwd.display().to_string(),
            )
        })
    }

    /// An id no chat has, for one made at `now`, in milliseconds. The count
    /// starts again at each launch, so a saved chat may have the id already
    /// where the clock stood still or was set back: loaded, or only in the
    /// history, whose ids are all from before `history.ids_from`.
    pub(crate) fn new_id(&mut self, now: u64) -> String {
        let state = lock(&self.state);
        let now = now.max(state.history.ids_from);
        loop {
            self.serial += 1;
            let id = format!("{now}-{}", self.serial);
            if state.chat(&id).is_none() {
                return id;
            }
        }
    }

    /// Starts the chat `message` asks for; its answer.
    pub(crate) fn start_chat(
        &mut self,
        host: &Handle,
        owner: &str,
        message: &Value,
    ) -> Result<Value, String> {
        let seed = Seed::of(&self.state, message)?;
        if seed.is_some() && message.get("host").is_some_and(Value::is_string) {
            return Err("a saved UI is changed on this computer".to_owned());
        }
        let (chat, cwd) = self.start(host, owner, message)?;
        let state = seed
            .map(|seed| seed.plant(&self.state, &chat))
            .transpose()?;
        Ok(json!({ "chat": chat, "cwd": cwd, "state": state.flatten() }))
    }

    fn start(
        &mut self,
        host: &Handle,
        owner: &str,
        message: &Value,
    ) -> Result<(String, String), String> {
        let ask = self.ask(message, "start")?;
        let shared = Arc::clone(&self.state);
        if ask.load.is_none() && ask.host.is_none() {
            // Taken and listed under one lock: its threads end a chat that
            // is in neither place.
            let mut state = lock(&shared);
            if let Some(chat) = state.take_warm(owner, &ask) {
                return Ok(self.list(&mut state, chat, &ask));
            }
        }
        let chat = self.new_chat(owner, &ask)?;
        let (id, cwd) = self.list(&mut lock(&shared), chat, &ask);
        if ask.host.is_some() {
            self.launch_there(host, &id, ask.load);
        } else {
            let numbered = ask.cwd.as_deref().and_then(place::numbered).is_some();
            self.launch(host, &id, &ask.agent, Path::new(&cwd), ask.load, numbered);
        }
        Ok((id, cwd))
    }

    /// Puts `chat` first among the chats, with the context `ask` gives it, and
    /// answers its id and folder.
    fn list(&mut self, state: &mut State, mut chat: Chat, ask: &Ask) -> (String, String) {
        let (id, cwd) = (chat.id.clone(), chat.cwd.clone());
        let asked = ask.cwd.as_deref().unwrap_or("");
        // One that goes on was told in its time.
        chat.fresh = ask.load.is_none();
        let context = ask.context.clone();
        let context = context.map(|context| place::named(context, asked, Path::new(&cwd)));
        chat.context = match &chat.host {
            Some(host) => context.map(|context| host.named(&context)),
            None => context,
        };
        state.chats.insert(0, chat);
        keep::trim(state, ask.agent == recording::AGENT, self.keep);
        if self
            .output_cache
            .as_ref()
            .is_some_and(|cached| state.chat(cached.chat_id()).is_none())
        {
            self.output_cache = None;
        }
        state.shown.show(&id);
        state.unsaved |= ask.agent != recording::AGENT;
        (id, cwd)
    }
}
