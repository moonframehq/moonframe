//! The two hosts give provider delivery a fraction of a 120 Hz frame.
//! Check between complete events, including stale mailbox notifications.
use std::time::{Duration, Instant};

pub(super) const LIMIT: usize = 64;
const SLICE: Duration = Duration::from_millis(1);

pub(super) struct Budget {
    started: Instant,
    remaining: usize,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self {
            started: Instant::now(),
            remaining: LIMIT,
        }
    }

    /// Always allow the first event, even after a preemption.
    pub(super) fn spent(&mut self) -> bool {
        self.remaining -= 1;
        self.remaining == 0 || self.started.elapsed() >= SLICE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_slow_delivery_ends_the_turn() {
        let mut budget = Budget::new();
        budget.started -= SLICE;
        assert!(budget.spent());
        assert!(budget.remaining > 0);
    }
}
