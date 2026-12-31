//! The user's last choice in a composer. Background work and apps that do
//! not opt in still use the configured default.
use {
    crate::{State, recording},
    moonkit_agents::{Selection, select_agent},
    serde_json::{Value, json},
};

impl State {
    /// Keep the choice through a temporary absence, but only offer it when
    /// this computer can start it.
    pub(super) fn preferred_agent(&self) -> Option<&str> {
        self.available_preference(self.preferred_agent.as_deref()?)
    }

    fn available_preference<'a>(&'a self, agent: &'a str) -> Option<&'a str> {
        select_agent(Some(agent), self.agents.iter().map(String::as_str))
            .and_then(Selection::preferred)
    }

    pub(super) fn prefer_agent(&mut self, agent: Option<&str>) -> Result<Option<Value>, String> {
        let Some(agent) = agent.filter(|agent| *agent != recording::AGENT) else {
            return Err("choose an installed agent".to_owned());
        };
        if self.available_preference(agent).is_none() {
            return Err(format!("`{agent}` is not installed here"));
        }
        if self.preferred_agent.as_deref() != Some(agent) {
            self.preferred_agent = Some(agent.to_owned());
            self.unsaved = true;
        }
        Ok(Some(json!({})))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            lock,
            tests::{chats, message, published, replies},
        },
        moonframe_providers::Native,
    };

    #[test]
    fn only_a_starter_can_choose_an_installed_agent_and_the_choice_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let settings = r#"{ "starters": ["shell"], "store": "STORE", "agent": "claude" }"#;
        let (mut first, host, seen) = chats(dir.path(), settings);
        let agents = vec!["claude".to_owned(), "pi".to_owned()];
        lock(&first.state).agents = agents.clone();
        let pick = message(r#"{ "prefer_agent": "pi" }"#);
        first.receive(&host, "window-1", pick.clone());
        assert_eq!(replies(&seen)[0]["ok"], false);
        assert!(published(&seen)["preferred_agent"].is_null());
        first.receive(&host, "shell/agent-chat#talk-1", pick);
        assert_eq!(published(&seen)["preferred_agent"], "pi");
        assert_eq!(published(&seen)["default"], "claude");
        first.receive(&host, "shell", message(r#"{ "prefer_agent": "missing" }"#));
        assert_eq!(replies(&seen).last().unwrap()["ok"], false);
        drop(first);

        let (mut again, host, seen) = chats(dir.path(), settings);
        assert!(published(&seen)["preferred_agent"].is_null());
        lock(&again.state).agents = agents;
        again.receive(&host, "shell", message(r#"{ "refresh": true }"#));
        assert_eq!(published(&seen)["preferred_agent"], "pi");
        again.receive(&host, "shell", message(r#"{ "prefer_agent": "claude" }"#));
        assert_eq!(published(&seen)["preferred_agent"], "claude");
    }
}
