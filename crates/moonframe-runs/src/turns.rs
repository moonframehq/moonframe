//! When a session worked: from a prompt to the end of its turn.

/// A log silent for this long in the middle of a turn was cut off, or its
/// computer slept: what follows is other work. A tool may well take minutes.
const SILENT: i64 = 20 * 60_000;
/// Turns this close are one.
const CLOSE: i64 = 5_000;

/// The end of a run that goes on, as the map has it.
pub(crate) const OPEN: i64 = -1;

/// Times are milliseconds since 1970.
#[derive(Clone, Debug, Default)]
pub(crate) struct Turns {
    done: Vec<(i64, i64)>,
    /// When the turn now under way began, and its last sign of life.
    open: Option<(i64, i64)>,
}

impl Turns {
    pub(crate) fn begin(&mut self, at: i64) {
        self.step(at);
        if self.open.is_none() {
            self.open = Some((at, at));
        }
    }

    /// Something happened in the turn under way, if there is one.
    pub(crate) fn step(&mut self, at: i64) {
        if let Some((start, last)) = self.open {
            if at - last > SILENT {
                self.close(start, last);
                self.open = Some((at, at));
            } else {
                self.open = Some((start, last.max(at)));
            }
        }
    }

    pub(crate) fn end(&mut self, at: i64) {
        self.step(at);
        if let Some((start, last)) = self.open.take() {
            self.close(start, last);
        }
    }

    fn close(&mut self, start: i64, end: i64) {
        // One second at least, to be seen at all.
        let end = end.max(start + 1000);
        match self.done.last_mut() {
            Some(last) if start - last.1 <= CLOSE => last.1 = last.1.max(end),
            _ => self.done.push((start, end)),
        }
    }

    pub(crate) fn first(&self) -> Option<i64> {
        let open = self.open.map(|(start, _)| start);
        self.done.first().map(|(start, _)| *start).or(open)
    }

    /// The runs as of `now`, the last one [`OPEN`] while it goes on.
    pub(crate) fn runs(&self, now: i64) -> Vec<(i64, i64)> {
        let mut runs = self.done.clone();
        if let Some((start, last)) = self.open {
            let end = if now - last > SILENT {
                last.max(start + 1000)
            } else {
                OPEN
            };
            match runs.last_mut() {
                Some(before) if start - before.1 <= CLOSE => before.1 = end,
                _ => runs.push((start, end)),
            }
        }
        runs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;

    #[test]
    fn a_turn_runs_from_its_prompt_to_its_end() {
        let mut turns = Turns::default();
        turns.step(5);
        assert_eq!(turns.first(), None);
        turns.begin(MINUTE);
        turns.step(3 * MINUTE);
        assert_eq!(turns.runs(4 * MINUTE), [(MINUTE, OPEN)]);
        turns.end(5 * MINUTE);
        turns.step(6 * MINUTE);
        assert_eq!(turns.runs(9 * MINUTE), [(MINUTE, 5 * MINUTE)]);
    }

    #[test]
    fn a_turn_cut_off_ends_where_its_log_does() {
        let mut turns = Turns::default();
        turns.begin(0);
        turns.step(2 * MINUTE);
        assert_eq!(turns.runs(60 * MINUTE), [(0, 2 * MINUTE)]);
        turns.begin(90 * MINUTE);
        turns.end(91 * MINUTE);
        let runs = [(0, 2 * MINUTE), (90 * MINUTE, 91 * MINUTE)];
        assert_eq!(turns.runs(99 * MINUTE), runs);
    }

    #[test]
    fn turns_that_follow_at_once_are_one() {
        let mut turns = Turns::default();
        turns.begin(0);
        turns.end(MINUTE);
        turns.begin(MINUTE + 2000);
        assert_eq!(turns.runs(MINUTE + 3000), [(0, OPEN)]);
        turns.end(2 * MINUTE);
        assert_eq!(turns.runs(9 * MINUTE), [(0, 2 * MINUTE)]);
    }
}
