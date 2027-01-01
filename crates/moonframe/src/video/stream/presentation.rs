/// A missed drawable never acknowledges the frame. Give a newly attached
/// layer a bounded time to become ready, then sleep until the next change.
#[derive(Default)]
pub(super) struct Presentation {
    pub(super) drawn: u64,
    attempted: u64,
    misses: u8,
}
impl Presentation {
    pub(super) fn exhausted(&self, generation: u64) -> bool {
        self.attempted == generation && self.misses >= 8
    }

    pub(super) fn retry(&mut self, generation: u64, submitted: bool) -> bool {
        if generation != self.attempted || submitted {
            self.attempted = generation;
            self.misses = 0;
        }
        if submitted {
            self.drawn = generation;
            return false;
        }
        self.misses = self.misses.saturating_add(1);
        !self.exhausted(generation)
    }
}

#[cfg(test)]
mod presentation_tests {
    #[test]
    fn only_submission_acknowledges_a_still() {
        let mut p = super::Presentation::default();
        assert!(p.retry(1, false));
        assert_eq!(p.drawn, 0);
        assert!(!p.retry(1, true));
        assert_eq!(p.drawn, 1);
        for _ in 0..8 {
            p.retry(2, false);
        }
        assert!(p.exhausted(2));
        assert_eq!(p.drawn, 1);
        assert!(p.retry(3, false));
    }
}
