//! The rest of a local selection, or the following Jellyfin episode.
//! Replacing the queue drops the receiver, so a slow request can never
//! put the previous show's episode into the current queue.
use {
    serde_json::{Value, json},
    std::{collections::VecDeque, sync::mpsc, thread, time::Instant},
};

#[derive(Default)]
pub struct Queue {
    items: VecDeque<Value>,
    pending: Option<mpsc::Receiver<(Option<Value>, Value)>>,
    segments: Value,
    ended: Option<Instant>,
    cancelled: bool,
}

impl Queue {
    pub fn local(paths: &Value) -> Self {
        let items = paths
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .skip(1)
            .map(|path| json!({"open":path,"title":path.rsplit('/').next()}))
            .collect();
        Self {
            items,
            ..Self::default()
        }
    }

    pub fn remote(play: Value) -> Self {
        let (send, recv) = mpsc::channel();
        thread::spawn(move || {
            let _ = send.send(crate::jellyfin::extras(&play));
        });
        Self {
            pending: Some(recv),
            ..Self::default()
        }
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub fn pop(&mut self) -> Option<Value> {
        self.ended = None;
        self.cancelled = false;
        self.items.pop_front()
    }

    pub fn update(&mut self, ended: bool, autoplay: bool) -> Option<u64> {
        if let Some(rx) = &self.pending
            && let Ok((next, segments)) = rx.try_recv()
        {
            self.items.extend(next);
            self.segments = segments;
            self.pending = None;
        }
        if !ended || !autoplay || self.items.is_empty() || self.cancelled {
            self.ended = None;
            return None;
        }
        Some(
            5_u64.saturating_sub(
                self.ended
                    .get_or_insert_with(Instant::now)
                    .elapsed()
                    .as_secs(),
            ),
        )
    }

    pub fn title(&self) -> Option<&str> {
        self.items.front()?.get("title")?.as_str()
    }

    pub fn segment(&self, at: f64) -> Option<&Value> {
        self.segments.as_array()?.iter().find(|seg| {
            seg["start"].as_f64().is_some_and(|start| at >= start)
                && seg["end"].as_f64().is_some_and(|end| at < end)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::queue::{Queue, json};
    #[test]
    fn countdown_respects_cancel_and_selection_order() {
        let mut queue = Queue::local(&json!(["a", "/films/b", "c"]));
        assert_eq!(queue.title(), Some("b"));
        assert_eq!(queue.update(true, false), None);
        assert_eq!(queue.update(true, true), Some(5));
        queue.cancel();
        assert_eq!(queue.update(true, true), None);
        assert_eq!(queue.pop().unwrap()["open"], "/films/b");
        assert_eq!(queue.title(), Some("c"));
        assert_eq!(queue.update(false, true), None);
        assert_eq!(queue.update(true, true), Some(5));
        queue.pop();
        assert_eq!(queue.update(true, true), None);
    }
}
