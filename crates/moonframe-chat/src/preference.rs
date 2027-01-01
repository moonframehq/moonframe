//! The user's last choice in a composer. Background work and apps that do
//! not opt in still use the configured default.
use {
    crate::{State, commands, recording},
    herdr_chat_protocol::{Agent, Command, CommandId},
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
        let agent = moonframe_chat_view::agent_id(agent);
        select_agent(Some(agent), self.agents.iter().map(String::as_str))
            .and_then(Selection::preferred)
    }

    /// Keep the choice with the provider even if the composer closes before
    /// the program answers. The command itself supplies the agent identity.
    pub(super) fn handoff(
        &mut self,
        from: &str,
        chat: &str,
        agent: Agent,
        reply: Value,
    ) -> Result<Option<Value>, String> {
        let command = commands::queue(
            self,
            from,
            chat,
            Command::SetAgent { agent },
            (reply, "agent"),
        )?;
        if self.chat(chat).is_some_and(|chat| chat.host.is_none()) {
            self.pending_preferences.push((command, agent));
        }
        Ok(None)
    }

    pub(super) fn finish_preference(&mut self, command: CommandId, accepted: bool) {
        let Some(index) = self
            .pending_preferences
            .iter()
            .position(|(id, _)| *id == command)
        else {
            return;
        };
        let (_, agent) = self.pending_preferences.remove(index);
        if accepted && self.available_preference(agent.wire_name()).is_some() {
            // Earlier picks may still be waiting on other chats. A later
            // rejected switch must not cancel this successful one.
            self.pending_preferences.drain(..index);
            self.remember(agent.wire_name());
        }
    }

    pub(super) fn prefer_agent(&mut self, agent: Option<&str>) -> Result<Option<Value>, String> {
        let Some(agent) = agent.filter(|agent| *agent != recording::AGENT) else {
            return Err("choose an installed agent".to_owned());
        };
        if self.available_preference(agent).is_none() {
            return Err(format!("`{agent}` is not installed here"));
        }
        self.pending_preferences.clear();
        self.remember(agent);
        Ok(Some(json!({})))
    }

    fn remember(&mut self, agent: &str) {
        let agent = moonframe_chat_view::agent_id(agent);
        if self.preferred_agent.as_deref() != Some(agent) {
            self.preferred_agent = Some(agent.to_owned());
            self.unsaved = true;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            Chat, connection, link, lock, remote,
            tests::{chats, message, published, replies},
        },
        herdr_chat_protocol::{Rejection, ServerMessage, write_frame},
        moonframe_providers::Native,
    };

    #[test]
    fn lumen_preferences_follow_the_installed_chat_key() {
        use herdr_chat_protocol::{Agent, CommandId};
        let mut state = crate::State {
            agents: vec!["codex".into(), "moltis".into()],
            ..Default::default()
        };
        state.prefer_agent(Some("lumen")).unwrap();
        assert_eq!(state.preferred_agent(), Some("moltis"));
        state.prefer_agent(Some("codex")).unwrap();
        let command = CommandId::random();
        state.pending_preferences.push((command, Agent::Moltis));
        state.finish_preference(command, true);
        assert_eq!(state.preferred_agent.as_deref(), Some("moltis"));
        state.agents.pop();
        assert_eq!(state.preferred_agent(), None);
        assert!(state.prefer_agent(Some("lumen")).is_err());
    }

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

    #[test]
    fn the_last_successful_pick_wins_even_when_two_chats_answer_out_of_order() {
        use herdr_chat_protocol::{Agent, CommandId};
        let mut state = crate::State {
            agents: vec!["pi".into(), "codex".into()],
            ..Default::default()
        };
        for accepted in [false, true] {
            let first = CommandId::random();
            let second = CommandId::random();
            state.pending_preferences = vec![(first, Agent::Pi), (second, Agent::Codex)];
            state.finish_preference(second, accepted);
            state.finish_preference(first, true);
            assert_eq!(
                state.preferred_agent(),
                Some(if accepted {
                    "codex"
                } else {
                    "pi"
                })
            );
            assert!(state.pending_preferences.is_empty());
        }
    }

    #[test]
    fn an_accepted_local_handoff_is_saved_without_the_composer_receiving_a_reply() {
        for case in [
            "accepted",
            "rejected",
            "remote",
            "opted out",
            "newer pick",
            "uninstalled",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let settings = r#"{ "starters": ["shell"], "store": "STORE" }"#;
            let (mut app, host, seen) = chats(dir.path(), settings);
            let mut chat = Chat::starting("c1".into(), "shell".into(), "claude".into(), "/".into());
            if case == "remote" {
                chat.host = Some(remote::Host::new("there".into(), "There".into()));
            }
            {
                let mut state = lock(&app.state);
                state.chats.push(chat);
                state.agents = vec!["claude".into(), "pi".into()];
            }
            app.receive(&host, "shell", message(r#"{ "prefer_agent": "claude" }"#));
            let switch = if case == "opted out" {
                r#"{ "agent": "pi", "chat": "c1" }"#
            } else {
                r#"{ "agent": "pi", "chat": "c1", "remember_agent": true }"#
            };
            app.receive(&host, "shell/agent-chat#talk-1", message(switch));
            let id = lock(&app.state).chats[0].held[0].0;
            assert_eq!(published(&seen)["preferred_agent"], "claude");

            // The composer has gone away. Only the provider sees the acknowledgement.
            if case == "newer pick" {
                app.receive(&host, "shell", message(r#"{ "prefer_agent": "claude" }"#));
            }
            if case == "uninstalled" {
                lock(&app.state).agents.retain(|agent| agent != "pi");
            }
            let mut frames = Vec::new();
            write_frame(&mut frames, &ServerMessage::Ack {
                id,
                rejected: (case == "rejected").then_some(Rejection::NotReady),
            })
            .unwrap();
            let ((_, writer), _peer) = connection::pair();
            link::session(&app.state, &host, "c1", (frames.as_slice(), writer));
            app.publish(&host);
            assert!(lock(&app.state).pending.is_empty());
            let expected = if case == "accepted" {
                "pi"
            } else {
                "claude"
            };
            assert_eq!(published(&seen)["preferred_agent"], expected, "{case}");
            assert_eq!(app.saved().unwrap()["preferred_agent"], expected, "{case}");
        }
    }
}
