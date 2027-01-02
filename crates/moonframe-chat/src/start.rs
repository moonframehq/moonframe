//! What a `start` asks for, and the chat it gets: one started ahead (see
//! `warm`) that fits, else a new one.

use {
    crate::{
        Chat, Chats, State, commands, keep, lock, missing, now_ms, offers, place, quiet::Tie,
        recording, versions::Seed,
    },
    moonframe_providers::{
        Handle,
        mcp::{self, Picks},
    },
    serde_json::{Value, json},
    std::{borrow::Cow, path::Path, sync::Arc},
};

const SERVERS: &str = "`servers` is `{ [\"<server>\"] = true or false }`";

/// What `{ start = .. }` and `{ warm = .. }` ask for.
pub(crate) struct Ask {
    pub(crate) agent: String,
    /// The folder, as the message names it.
    pub(crate) cwd: Option<String>,
    /// The other computer to start it on.
    pub(crate) host: Option<String>,
    /// The settings picked, encoded.
    pub(crate) settings: Option<offers::Launch>,
    context: Option<String>,
    load: Option<String>,
    /// The user's MCP servers picked for it.
    servers: Picks,
}

impl Chats {
    /// Reads `message`, whose `action` names the agent.
    pub(crate) fn ask(&self, message: &Value, action: &str) -> Result<Ask, String> {
        let text = |key: &str| message.get(key).and_then(Value::as_str);
        let host = text("host").filter(|host| !host.is_empty());
        let agent = match (text(action).filter(|agent| !agent.is_empty()), host) {
            (Some(agent), _) => moonframe_chat_view::agent_id(agent).to_owned(),
            (None, None) => lock(&self.state).default_agent().to_owned(),
            (None, Some(host)) => {
                let state = lock(&self.state);
                let prefers = text("prefers").unwrap_or(state.default_agent.name());
                let there = state.remote.hosts.offers(host).iter();
                let there: Vec<String> = there.map(|offer| offer.agent.clone()).collect();
                missing::default(prefers, &there).to_owned()
            },
        };
        if agent == crate::program::goose::ID {
            if host.is_some() {
                return Err("Goose is available only on this computer.".into());
            }
            if !lock(&self.state).agents.contains(&agent) {
                return Err(crate::program::goose::MISSING.into());
            }
        }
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
            servers: picks_of(message.get("servers"))?,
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
            folder: cwd.canonicalize().ok(),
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
        if message.get("branch_from").is_some() {
            return self.start_branch(host, owner, message);
        }
        let seed = Seed::of(&self.state, message)?;
        if seed.is_some() && message.get("host").is_some_and(Value::is_string) {
            return Err("a saved UI is changed on this computer".to_owned());
        }
        let (chat, cwd) = self.start(host, owner, message)?;
        if seed.is_none() && owner == "shell" && message["cwd"] == "user:mods/window-*" {
            let mut state = lock(&self.state);
            if state.versions.repair
                && let Some(new) = state.chat_mut(&chat)
                && new.fresh
                && new.host.is_none()
                && new.agent != recording::AGENT
            {
                new.validation = Some(Default::default());
            }
        }
        let state = seed
            .map(|seed| seed.plant(&self.state, &chat))
            .transpose()?;
        Ok(json!({ "chat": chat, "cwd": cwd, "state": state.flatten() }))
    }

    /// A branch always owns a fresh folder, process and native session.
    /// Validate the source and prepare the copy before registering the chat.
    fn start_branch(
        &mut self,
        host: &Handle,
        owner: &str,
        message: &Value,
    ) -> Result<Value, String> {
        if owner != "shell"
            || message["cwd"] != "user:mods/window-*"
            || ["host", "load", "seed", "quiet"]
                .iter()
                .any(|key| message.get(key).is_some())
        {
            return Err("Choose a new local Simple window for the copy.".into());
        }
        let mut ask = self.ask(message, "start")?;
        let copy = crate::versions::branch::Copy::read(&self.state, message)?;
        let mut chat = self.new_chat(owner, &ask)?;
        let folder = Path::new(&chat.cwd);
        if let Err(error) = give_servers(folder, &ask).and_then(|()| copy.plant(&self.state, &chat))
        {
            // This folder was exclusively allocated above. No agent has run.
            let _ = std::fs::remove_dir_all(folder);
            return Err(error);
        }
        let response = json!({"chat":chat.id,"cwd":chat.cwd,"state":copy.state,"draft":copy.history.draft,"title":copy.history.title});
        let mut context = ask.context.take().unwrap_or_default();
        context.push_str("\n\n");
        context.push_str(&copy.history.context());
        ask.context = Some(context);
        let shared = Arc::clone(&self.state);
        let (id, cwd) = {
            let mut state = lock(&shared);
            copy.history.install(&state, &mut chat);
            self.list(&mut state, chat, &ask)
        };
        self.launch(host, &id, &ask.agent, Path::new(&cwd), None, true);
        Ok(response)
    }

    fn start(
        &mut self,
        host: &Handle,
        owner: &str,
        message: &Value,
    ) -> Result<(String, String), String> {
        let ask = self.ask(message, "start")?;
        let quiet = Tie::asked(message, host.origin())?;
        let shared = Arc::clone(&self.state);
        // The one started ahead is for the user's next chat, not a quiet one.
        if ask.load.is_none() && ask.host.is_none() && quiet.is_none() {
            let ahead = lock(&shared).warm_folder(owner, &ask);
            if let Some(cwd) = ahead {
                give_servers(Path::new(&cwd), &ask)?;
            }
            // Taken and listed under one lock: its threads end a chat that
            // is in neither place.
            let mut state = lock(&shared);
            if let Some(chat) = state.take_warm(owner, &ask) {
                return Ok(self.list(&mut state, chat, &ask));
            }
        }
        let chat = Chat {
            quiet,
            ..self.new_chat(owner, &ask)?
        };
        if let Err(error) = give_servers(Path::new(&chat.cwd), &ask) {
            // Made for it alone, and still empty.
            let _ = std::fs::remove_dir(&chat.cwd);
            return Err(error);
        }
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
        state.show(&id);
        state.unsaved |= ask.agent != recording::AGENT;
        (id, cwd)
    }
}

/// `{ ["linear"] = false }`. A Luau table with nothing in it is a list.
fn picks_of(servers: Option<&Value>) -> Result<Picks, String> {
    let picks = match servers {
        None | Some(Value::Null) => return Ok(Picks::new()),
        Some(Value::Array(none)) if none.is_empty() => return Ok(Picks::new()),
        Some(Value::Object(picks)) => picks,
        Some(_) => return Err(SERVERS.to_owned()),
    };
    (picks.iter())
        .map(|(name, on)| Some((name.clone(), on.as_bool()?)))
        .collect::<Option<_>>()
        .ok_or_else(|| SERVERS.to_owned())
}

/// Gives a new chat of a numbered folder, `cwd`, the servers picked for it,
/// before its agent is asked anything.
fn give_servers(cwd: &Path, ask: &Ask) -> Result<(), String> {
    if ask.host.is_some() || ask.cwd.as_deref().and_then(place::numbered).is_none() {
        return Ok(());
    }
    let window = moonframe_providers::editable().and_then(|editable| place::window(cwd, editable));
    let name = window.as_deref().and_then(Path::file_name);
    let Some(name) = name.and_then(|name| name.to_str()) else {
        return Ok(());
    };
    match mcp::pick(name, &ask.servers) {
        Err(error) if ask.servers.is_empty() => {
            tracing::warn!("chat: the MCP servers of `{name}` before it stay: {error}");
            Ok(())
        },
        Err(error) => Err(format!("The tools picked were not saved: {error}")),
        Ok(()) => Ok(()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::picks_of, serde_json::json};

    #[test]
    fn picks_are_servers_by_name_on_or_off() {
        let picks = picks_of(Some(&json!({ "linear": false, "my notes": true }))).unwrap();
        assert_eq!(picks.get("linear"), Some(&false));
        assert_eq!(picks.get("my notes"), Some(&true));
        for none in [None, Some(json!(null)), Some(json!([])), Some(json!({}))] {
            assert!(picks_of(none.as_ref()).unwrap().is_empty(), "{none:?}");
        }
        for wrong in [json!(["linear"]), json!({ "linear": "off" }), json!(true)] {
            assert!(picks_of(Some(&wrong)).is_err(), "{wrong}");
        }
    }
}
