//! The sub-agents a view has open: only their steps are shared, as those of
//! all in a long chat would be many times the rest of it.

use {
    crate::{Chat, Phase, State, lock},
    herdr_chat_protocol::{ActivityKind, Command, Transcript},
    moonframe_chat_view::{ChatView, SubagentSteps, SubagentView, subagent_steps},
    serde_json::Value,
    std::sync::Mutex,
};

/// Never queue an individual stop for the next connection. An approval or
/// an in-progress tool alone does not confer permission to stop a child.
pub(super) fn validate_stop(chat: &Chat, command: &Command, waits: bool) -> Result<(), String> {
    let Command::StopActivity { call_id } = command else {
        return Ok(());
    };
    if chat.agent != "moltis" {
        return Ok(());
    }
    let activity = chat.transcript.as_ref().and_then(|t| t.activity(call_id));
    if chat.phase != Phase::Live
        || chat.writer.is_none()
        || !chat.held.is_empty()
        || waits
        || !activity.is_some_and(|a| a.is_running() && a.stoppable)
    {
        return Err("This activity can no longer be stopped.".into());
    }
    Ok(())
}

/// The spawn tool may have already returned a launch receipt, or have
/// scrolled out of the bounded tool list. The live activity owns its status.
pub(super) fn moltis(chat: &Chat, transcript: &Transcript, view: &mut ChatView, limit: usize) {
    if chat.agent != "moltis" {
        return;
    }
    let live = chat.phase == Phase::Live;
    let ended = matches!(chat.phase, Phase::Ended(_) | Phase::Failed(_));
    if ended {
        view.activities.clear();
        view.running_subagents = 0;
    } else if !live {
        for activity in &mut view.activities {
            activity.stoppable = false;
        }
    }
    if limit == 0 {
        return;
    }
    for agent in &mut view.subagents {
        agent.stoppable &= live && agent.status == "running";
    }
    for activity in &transcript.activities {
        let background = activity.label.starts_with("Background · ");
        if activity.kind != ActivityKind::Subagent || (!background && !activity.is_running()) {
            continue;
        }
        if let Some(agent) = view
            .subagents
            .iter_mut()
            .find(|a| a.call_id == activity.call_id)
        {
            // A background result is a separately approved tool request.
            // Never present the immediate launch acknowledgement as that result.
            if background {
                if !activity.is_running() {
                    agent.detail = activity.detail.as_deref().map(summary);
                }
                if let Some(open) = view.opened.iter_mut().find(|o| o.call_id == agent.call_id) {
                    open.result = None;
                }
            }
            continue;
        }
        if !activity.is_running() || activity.call_id.is_empty() || activity.call_id.len() > 256 {
            continue;
        }
        if view.subagents.len() >= limit {
            let Some(index) = view.subagents.iter().position(|a| a.status != "running") else {
                continue;
            };
            view.subagents.remove(index);
        }
        view.subagents.push(SubagentView {
            call_id: activity.call_id.clone(),
            label: summary(&activity.label),
            detail: activity.detail.as_deref().map(summary),
            started_ms: Some(activity.started_ms),
            status: "running",
            stoppable: live && activity.stoppable,
            turn: None,
            prompt: None,
            took: None,
            ended_ms: None,
        });
    }
    if ended {
        for agent in &mut view.subagents {
            if agent.status == "running" {
                agent.detail = Some("Interrupted".into());
            }
        }
    }
}

// Keep the same single-line byte budget as the chat view's sub-agent list.
fn summary(text: &str) -> String {
    text[..text.floor_char_boundary(200)]
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The most open at once in a chat, over the windows that show it.
const MOST: usize = 4;

/// The window that opened each, as two may show the same one: closed in one, it
/// stays open in the other.
#[derive(Default)]
pub(crate) struct Opened(Vec<(Option<u64>, String)>);

impl Opened {
    fn open(&mut self, window: Option<u64>, call: &str) {
        self.close(window, call);
        self.0.push((window, call.to_owned()));
        if self.0.len() > MOST {
            self.0.remove(0);
        }
    }

    fn close(&mut self, window: Option<u64>, call: &str) {
        self.0
            .retain(|(from, open)| *from != window || open != call);
    }

    pub(crate) fn steps(&self, transcript: &Transcript) -> Vec<SubagentSteps> {
        let mut calls: Vec<&str> = Vec::new();
        for (_, call) in &self.0 {
            if !calls.contains(&call.as_str()) {
                calls.push(call);
            }
        }
        calls
            .into_iter()
            .filter_map(|call| subagent_steps(transcript, call))
            .collect()
    }
}

/// `open_subagent` and `close_subagent`, from `window`, of a chat of `owner`'s.
pub(super) fn handle(
    state: &Mutex<State>,
    (window, owner): (Option<u64>, &str),
    action: &str,
    message: &Value,
) -> Result<Option<Value>, String> {
    let text = |key: &str| message.get(key).and_then(Value::as_str);
    let call = text(action)
        .filter(|call| !call.is_empty() && call.len() <= 256)
        .ok_or("which sub-agent?")?;
    let mut state = lock(state);
    let chat = state
        .chat_mut(text("chat").unwrap_or_default())
        .filter(|chat| chat.owner == owner)
        .ok_or("no such chat")?;
    if action == "open_subagent" {
        chat.opened.open(window, call);
    } else {
        chat.opened.close(window, call);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_few_opened_stay_open_each_once() {
        let mut opened = Opened::default();
        for call in ["a", "b", "c", "a", "d", "e"] {
            opened.open(None, call);
        }
        let calls = |opened: &Opened| -> Vec<String> {
            opened.0.iter().map(|(_, call)| call.clone()).collect()
        };
        assert_eq!(calls(&opened), ["c", "a", "d", "e"]);
        opened.close(None, "a");
        assert_eq!(calls(&opened), ["c", "d", "e"]);
    }

    #[test]
    fn one_open_in_two_windows_stays_open_as_one_closes_it() {
        let mut opened = Opened::default();
        opened.open(Some(1), "a");
        opened.open(Some(2), "a");
        opened.close(Some(1), "a");
        assert_eq!(opened.0, [(Some(2), "a".to_owned())]);
    }
}
