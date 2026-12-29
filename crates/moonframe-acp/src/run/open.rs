//! Opening a run's session: `session/new`, then the permission mode the
//! settings give the mod's sessions, then the prompt.

use {
    super::{Pending, Run, model_name, wire},
    crate::{Allow, session},
    serde_json::{Value, json},
};

impl Run {
    pub(super) fn open_session(&mut self) {
        let servers = if self.allow == Allow::None {
            Vec::new()
        } else {
            moonframe_providers::mcp::for_owner(&self.owner, &self.id, self.agent.name)
        };
        let params = session::new(&self.cwd, &servers, self.meta.as_ref());
        self.request_rpc("session/new", &params, Pending::NewSession);
    }

    /// The agent answered `session/new` with `value`.
    pub(super) fn opened(&mut self, value: Value, now: u64) {
        if let Some(model) = model_name(&value) {
            self.model = Some(model);
        }
        let Ok(response) = serde_json::from_value::<wire::NewSessionResponse>(value) else {
            return self.fail("the agent's session was invalid".to_owned(), now);
        };
        let id = response.session_id.0.to_string();
        self.session = Some(id.clone());
        let at = self.timing.now();
        self.timing.session.get_or_insert(at);
        let Some(mode) = session::mode(self.meta.as_ref()) else {
            return self.settled(now);
        };
        // No prompt before the agent took it, and none at all should it
        // refuse: in a mode of its own it may use tools without asking.
        let params = json!({ "sessionId": id, "modeId": mode });
        self.request_rpc("session/set_mode", &params, Pending::Mode);
    }

    /// The session can take a prompt. A warm agent waits for its run's.
    pub(super) fn settled(&mut self, now: u64) {
        if self.prompt.is_empty() {
            self.ready = true;
        } else {
            self.send_prompt(now);
        }
    }
}
