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
    pub fn request(&self, prompt: String) -> Vec<ChatMessage> {
        let mut messages = Vec::with_capacity(self.count + 1);
        for (turn, _) in &self.turns {
            messages.extend_from_slice(turn);
        }
        messages.push(ChatMessage::user(prompt));
        messages
    }

    pub fn commit(&mut self, mut messages: Vec<ChatMessage>, compaction: Compaction) {
        let turn = match compaction.0.into_inner().unwrap() {
            Snapshot::Captured(count, mut compact) => {
                compact.extend(messages.drain(count..));
                *self = Self::default();
                compact
            },
            Snapshot::Original | Snapshot::Pending(_) => messages.split_off(self.count),
        };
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
    fn commits_compacted_prefix_once_and_evicts_whole_turns() {
        let mut history = History::default();
        history.commit(history.request("old".into()), Compaction::default());
        let mut messages = history.request("new".into());
        let snapshot = Compaction::default();
        snapshot.begin(messages.len());
        let summary = ChatMessage::user("summary");
        snapshot.capture(&[summary.clone(), ChatMessage::user("new")]);
        messages.push(ChatMessage::assistant("reply"));
        history.commit(messages, snapshot);
        assert_eq!(history.request("next".into()), [
            summary,
            ChatMessage::user("new"),
            ChatMessage::assistant("reply"),
            ChatMessage::user("next")
        ]);
        for _ in 0..6 {
            let mut messages = history.request("test".into());
            messages.push(ChatMessage::assistant("x".repeat(MAX_BYTES / 3)));
            history.commit(messages, Compaction::default());
            assert!(history.bytes <= MAX_BYTES);
        }
        assert_eq!(history.count, 4);
        let abandoned = history.request("cancelled".into());
        drop(abandoned);
        assert_eq!(history.count, 4);
    }
}
