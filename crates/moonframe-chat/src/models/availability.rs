//! A saved endpoint can still be alive after a helper downgrade. Keep
//! reading its history, but do not use the old worker as an authority for
//! what this installation may start, send or approve.
use {
    crate::{Chat, Phase, State},
    herdr_chat_protocol::Command,
    moonframe_providers::Handle,
    serde_json::{Value, json},
};

pub(crate) const UNAVAILABLE: &str =
    "Lumen is unavailable. Re-enable it or update sheprd-acp to continue.";

pub(crate) fn allowed_while_paused(command: &Command) -> bool {
    matches!(
        command,
        Command::Cancel | Command::StopActivity { .. } | Command::LoadHistory { .. }
    )
}

fn switches_to_moltis(command: &Command) -> bool {
    matches!(command, Command::SetAgent { agent } if agent.wire_name() == "moltis")
}

impl Chat {
    // A cursor Welcome precedes replay, so it cannot revalidate an old
    // permission or a draft's destination. Ask for a fresh snapshot instead.
    pub(crate) fn needs_snapshot(&self) -> bool {
        self.pinned()
            || self.agent == "moltis"
                && self
                    .transcript
                    .as_ref()
                    .is_some_and(|t| !t.permissions.is_empty())
    }

    fn current_answer(&self, command: &Command) -> bool {
        let Some(t) = &self.transcript else {
            return false;
        };
        if self.writer.is_none()
            || self.phase != Phase::Live
            || self.restarts()
            || !self.held.is_empty()
        {
            return false;
        }
        t.permissions.iter().any(|request| match command {
            Command::Answer { permission, option } => {
                request.id == *permission
                    && request.question.is_none()
                    && request.options.iter().any(|o| o.id == *option)
            },
            Command::AnswerQuestion { permission, .. } => {
                request.id == *permission && request.question.is_some()
            },
            _ => false,
        })
    }

    pub(crate) fn local_moltis(&self) -> bool {
        self.host.is_none() && self.agent == "moltis"
    }
}

impl State {
    pub(crate) fn moltis_available(&self) -> bool {
        self.agents.iter().any(|agent| agent == "moltis")
    }

    pub(crate) fn moltis_paused(&self, id: &str) -> bool {
        self.chat(id).is_some_and(Chat::local_moltis) && !self.moltis_available()
    }

    pub(crate) fn require_moltis_if_local(&self, id: &str) -> Result<(), String> {
        if self.moltis_paused(id) {
            return Err(UNAVAILABLE.into());
        }
        Ok(())
    }

    pub(crate) fn check_moltis_command(&self, id: &str, command: &Command) -> Result<(), String> {
        let Some(chat) = self.chat(id) else {
            return Ok(());
        };
        if allowed_while_paused(command) {
            return Ok(());
        }
        if chat.host.is_none()
            && (switches_to_moltis(command) || chat.local_moltis())
            && !self.moltis_available()
        {
            return Err(UNAVAILABLE.into());
        }
        if chat.pinned()
            && (matches!(command, Command::SetAgent { .. })
                || matches!(command, Command::SetOption { id, .. } if id == "model"))
        {
            return Err("Wait for the first prompt or cancel it before changing models.".into());
        }
        if chat.agent == "moltis"
            && matches!(
                command,
                Command::Answer { .. } | Command::AnswerQuestion { .. }
            )
            && !chat.current_answer(command)
        {
            return Err("Reconnect and review the current request.".into());
        }
        Ok(())
    }

    // Called under the same lock as the inventory change. Held commands
    // and Auto must not spring back into action on a later re-enable.
    pub(crate) fn update_moltis_access(&mut self, host: &Handle) {
        let paused = !self.moltis_available();
        let mut stopped = Vec::new();
        let mut refused = Vec::new();
        for chat in self
            .chats
            .iter_mut()
            .chain(self.warm.iter_mut().map(|w| &mut w.chat))
        {
            if !chat.local_moltis() {
                if paused
                    && chat.host.is_none()
                    && let Some(index) = chat
                        .held
                        .iter()
                        .position(|(_, cmd)| switches_to_moltis(cmd))
                {
                    // Subsequent prompts targeted the requested agent.
                    // Never let them fall through to the previous one.
                    refused.extend(chat.held.drain(index..).map(|(id, _)| id));
                }
                continue;
            }
            if let Some(line) = &mut chat.writer {
                line.moltis_paused = paused;
            }
            if paused {
                chat.drop_waiting();
                self.autos.disable(&chat.id);
                stopped.push(chat.id.clone());
            }
        }
        for id in stopped {
            self.settle(host, &id, UNAVAILABLE);
        }
        for id in refused {
            self.refuse(host, id, UNAVAILABLE);
        }
    }
}

/// Only the projected controls change. Keep the actual transcript intact.
pub(crate) fn restrict(chat: &mut Value, looking: bool) {
    if chat["host"].is_object() {
        return;
    }
    if chat["agent"] != "moltis" {
        if let Some(agents) = chat
            .get_mut("view")
            .and_then(|view| view.get_mut("agents"))
            .and_then(Value::as_array_mut)
        {
            agents.retain(|choice| choice["id"] != "moltis");
        }
        return;
    }
    let Some(record) = chat.as_object_mut() else {
        return;
    };
    // Replace the error field within the published record's size budget.
    record.remove("error");
    record.insert(
        "unavailable".into(),
        json!(if looking {
            "Checking for Lumen…"
        } else {
            UNAVAILABLE
        }),
    );
    record.remove("asks");
    record.remove("needs_model");
    record.remove("sign_in");
    record.insert("waiting".into(), Value::Bool(false));
    if let Some(view) = record.get_mut("view").and_then(Value::as_object_mut) {
        for key in ["mode", "model", "effort", "suggestions"] {
            view.remove(key);
        }
        for key in ["permissions", "queue", "settings", "commands", "agents"] {
            if let Some(values) = view.get_mut(key).and_then(Value::as_array_mut) {
                values.clear();
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
