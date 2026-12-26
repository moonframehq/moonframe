//! The sub-agents a view has open: only their steps are shared, as those of
//! all in a long chat would be many times the rest of it.

use {
    crate::{State, lock},
    herdr_chat_protocol::Transcript,
    moonframe_chat_view::{SubagentSteps, subagent_steps},
    serde_json::Value,
    std::sync::Mutex,
};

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
