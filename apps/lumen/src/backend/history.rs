//! Commit only successful turns. Moonkit compacts a request copy and returns
//! the original messages, so keep the compacted prefix and only the new suffix.
use {
    moonkit_llm::ChatMessage,
    std::{collections::VecDeque, io, sync::Mutex},
};

const MAX_BYTES: usize = 2 << 20;
const MAX_MESSAGES: usize = 4096;

#[derive(Default)]
pub(super) struct History {
    // A session has one endpoint and account. Only the model can change.
    model: String,
    turns: VecDeque<(Vec<ChatMessage>, usize)>,
    bytes: usize,
    count: usize,
}

#[derive(Default)]
pub(super) struct Compaction(Mutex<Snapshot>);

#[derive(Default)]
enum Snapshot {
    // keep-sorted start
    Captured(usize, Vec<ChatMessage>),
    #[default]
    Original,
    Pending(usize),
    // keep-sorted end
}

impl Compaction {
    pub fn begin(&self, count: usize) {
        *self.0.lock().unwrap() = Snapshot::Pending(count);
    }

    pub fn capture(&self, request: &[ChatMessage]) {
        let mut snapshot = self.0.lock().unwrap();
        if let Snapshot::Pending(count) = *snapshot {
            *snapshot = Snapshot::Captured(count, request.to_vec());
        }
    }
}

// Charge the serialized size including tool metadata without allocating JSON.
#[derive(Default)]
struct Size(usize);

impl io::Write for Size {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl History {
    pub fn request(&self, model: &str, prompt: String) -> Vec<ChatMessage> {
        let mut messages = Vec::with_capacity(self.count + 1);
        for (turn, _) in &self.turns {
            messages.extend_from_slice(turn);
        }
        // Sanitize a single contiguous copy so rewritten call IDs stay
        // unique across turns. A failed switch leaves the original intact.
        if !messages.is_empty() && self.model != model {
            moonkit_harness::portable_history(&mut messages);
        }
        messages.push(ChatMessage::user(prompt));
        messages
    }

    pub fn commit(&mut self, model: &str, mut messages: Vec<ChatMessage>, compaction: Compaction) {
        let turn = match compaction.0.into_inner().unwrap() {
            Snapshot::Captured(count, mut compact) => {
                compact.extend(messages.drain(count..));
                *self = Self::default();
                compact
            },
            Snapshot::Original | Snapshot::Pending(_) if self.model != model => {
                // Keep the sanitized prefix for subsequent calls on this model.
                // Preserve turn boundaries for eviction and remeasure changed IDs.
                let turn = messages.split_off(self.count);
                let mut prefix = messages.into_iter();
                for (mut previous, _) in std::mem::take(self).turns {
                    let len = previous.len();
                    previous.clear();
                    previous.extend(prefix.by_ref().take(len));
                    self.push(previous);
                }
                turn
            },
            Snapshot::Original | Snapshot::Pending(_) => messages.split_off(self.count),
        };
        if self.model != model {
            model.clone_into(&mut self.model);
        }
        self.push(turn);
    }

    fn push(&mut self, turn: Vec<ChatMessage>) {
        let mut size = Size::default();
        if serde_json::to_writer(&mut size, &turn).is_err() {
            *self = Self::default();
            return;
        }
        self.count += turn.len();
        self.bytes += size.0;
        self.turns.push_back((turn, size.0));
        while self.bytes > MAX_BYTES || self.count > MAX_MESSAGES {
            let (old, bytes) = self.turns.pop_front().unwrap();
            self.count -= old.len();
            self.bytes -= bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_strips_private_state_only_on_success_and_retains_turn_boundaries() {
        let mut history = History::default();
        for id in ["a", "b"] {
            let mut messages = history.request("one", id.into());
            messages.push(ChatMessage::Assistant {
                content: Some("visible".into()),
                reasoning: Some("private".into()),
                tool_calls: vec![moonkit_llm::ToolCall {
                    id: id.into(),
                    name: "panel".into(),
                    arguments: serde_json::json!({"id": "task"}),
                    metadata: Some(serde_json::Map::new()),
                    argument_diagnostic: None,
                }],
            });
            messages.push(ChatMessage::tool(id, "ok"));
            history.commit("one", messages, Compaction::default());
        }
        let before = history.request("one", "next".into());
        let switched = history.request("two", "next".into());
        assert_eq!(before, history.request("one", "next".into()));
        assert_ne!(before, switched);
        for [_, assistant, result] in switched.as_chunks::<3>().0 {
            let ChatMessage::Assistant {
                content,
                reasoning,
                tool_calls,
            } = assistant
            else {
                panic!()
            };
            assert_eq!(content.as_deref(), Some("visible"));
            assert!(reasoning.is_none());
            assert!(tool_calls[0].metadata.is_none());
            assert_eq!(result, &ChatMessage::tool(&tool_calls[0].id, "ok"));
        }
        history.commit("two", switched.clone(), Compaction::default());
        assert_eq!(
            history.request("two", "more".into())[..switched.len()],
            switched
        );
        assert_eq!(
            history
                .turns
                .iter()
                .map(|(t, _)| t.len())
                .collect::<Vec<_>>(),
            [3, 3, 1]
        );
        assert_eq!(
            history.bytes,
            history
                .turns
                .iter()
                .map(|(t, _)| serde_json::to_vec(t).unwrap().len())
                .sum::<usize>()
        );
    }

    #[test]
    fn commits_compacted_prefix_once_and_evicts_whole_turns() {
        let mut history = History::default();
        history.commit(
            "one",
            history.request("one", "old".into()),
            Compaction::default(),
        );
        let mut messages = history.request("one", "new".into());
        let snapshot = Compaction::default();
        snapshot.begin(messages.len());
        let summary = ChatMessage::user("summary");
        snapshot.capture(&[summary.clone(), ChatMessage::user("new")]);
        messages.push(ChatMessage::assistant("reply"));
        history.commit("one", messages, snapshot);
        assert_eq!(history.request("one", "next".into()), [
            summary,
            ChatMessage::user("new"),
            ChatMessage::assistant("reply"),
            ChatMessage::user("next")
        ]);
        for _ in 0..6 {
            let mut messages = history.request("one", "test".into());
            messages.push(ChatMessage::assistant("x".repeat(MAX_BYTES / 3)));
            history.commit("one", messages, Compaction::default());
            assert!(history.bytes <= MAX_BYTES);
        }
        assert_eq!(history.count, 4);
        let abandoned = history.request("one", "cancelled".into());
        drop(abandoned);
        assert_eq!(history.count, 4);
    }
}
