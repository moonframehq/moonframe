//! The sub-agents a view has open: only their steps are shared, as those of
//! all in a long chat would be many times the rest of it.

use {
    crate::{State, lock},
    herdr_chat_protocol::Transcript,
    moonframe_chat_view::{SubagentSteps, subagent_steps},
    serde_json::Value,
    std::sync::Mutex,
};

/// The most open at once in a chat, which several windows may show.
const MOST: usize = 4;

#[derive(Default)]
pub(crate) struct Opened(Vec<String>);

impl Opened {
    fn open(&mut self, call: &str) {
        self.close(call);
        self.0.push(call.to_owned());
        if self.0.len() > MOST {
            self.0.remove(0);
        }
    }

    fn close(&mut self, call: &str) {
        self.0.retain(|open| open != call);
    }

    pub(crate) fn steps(&self, transcript: &Transcript) -> Vec<SubagentSteps> {
        self.0
            .iter()
            .filter_map(|call| subagent_steps(transcript, call))
            .collect()
    }
}

/// `open_subagent` and `close_subagent`, of a chat of `owner`'s.
pub(super) fn handle(
    state: &Mutex<State>,
    owner: &str,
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
        chat.opened.open(call);
    } else {
        chat.opened.close(call);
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
            opened.open(call);
        }
        assert_eq!(opened.0, ["c", "a", "d", "e"]);
        opened.close("a");
        assert_eq!(opened.0, ["c", "d", "e"]);
    }
}
