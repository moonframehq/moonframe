//! What stands between a line an app typed and the Return that runs it: the
//! terminal hears no key until the line has been in sight for a moment in
//! which nobody typed. A terminal takes the keyboard as it appears, so
//! someone writing elsewhere would otherwise run it with their next Return.

use {
    crate::Screen,
    std::time::{Duration, Instant},
};

/// How long the line is in sight, with no key pressed, before keys count.
const QUIET: Duration = Duration::from_millis(700);
/// The least columns a line can be read in.
const MIN_COLS: u16 = 20;

/// The guard of one terminal that started with a draft.
#[derive(Clone, Debug)]
pub struct Draft {
    /// The line, without its spaces: a wrapped one breaks at any of them.
    line: String,
    /// Since when it is in sight and no key was pressed.
    quiet: Option<Instant>,
    /// The user has seen it and pressed a key: the terminal is theirs from
    /// then on, as what runs in it may ask for more.
    seen: bool,
}

impl Draft {
    pub fn new(line: &str) -> Self {
        Self {
            line: line.chars().filter(|ch| !ch.is_whitespace()).collect(),
            quiet: None,
            seen: false,
        }
    }

    /// The terminal appeared, again or for the first time.
    pub fn appeared(&mut self) {
        self.quiet = None;
    }

    /// `screen` was painted at `now`.
    pub fn painted(&mut self, screen: &Screen, now: Instant) {
        if self.seen {
            return;
        }
        if !self.in_sight(screen) {
            self.quiet = None;
            return;
        }
        self.quiet.get_or_insert(now);
    }

    /// Whether a key pressed at `now` goes to the shell. One that does not
    /// starts the wait again.
    pub fn takes_key(&mut self, now: Instant) -> bool {
        if self.seen {
            return true;
        }
        let Some(quiet) = self.quiet else {
            return false;
        };
        self.seen = now.saturating_duration_since(quiet) >= QUIET;
        self.quiet = Some(now);
        self.seen
    }

    fn in_sight(&self, screen: &Screen) -> bool {
        if screen.cols < MIN_COLS {
            return false;
        }
        let text: String = screen
            .cells
            .iter()
            .filter(|cell| !cell.spacer && !cell.wrap_spacer)
            .map(|cell| cell.ch)
            .filter(|ch| !ch.is_whitespace() && *ch != '\0')
            .collect();
        text.contains(&self.line)
    }
}

#[cfg(test)]
mod tests {
    use {super::*, crate::Cell};

    fn screen(cols: u16, text: &str) -> Screen {
        let cells = text.chars().map(|ch| Cell {
            ch,
            ..Cell::default()
        });
        Screen {
            cols,
            rows: 1,
            cells: cells.collect(),
            ..Screen::default()
        }
    }

    #[test]
    fn a_return_meant_for_elsewhere_runs_nothing() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut draft = Draft::new("brew install x");
        // Not there yet, however long it takes.
        assert!(!draft.takes_key(at(5_000)));
        draft.painted(&screen(80, "~ % "), at(5_100));
        assert!(!draft.takes_key(at(9_000)));
        draft.painted(&screen(80, "~ % brew install x"), at(10_000));
        // Someone goes on typing: each key starts the wait again.
        for ms in [10_100, 10_600, 11_100, 11_600] {
            assert!(!draft.takes_key(at(ms)), "{ms}");
        }
        // Hidden and shown again, it is not in sight any more.
        draft.appeared();
        assert!(!draft.takes_key(at(20_000)));
        draft.painted(&screen(80, "~ % brew install x"), at(20_100));
        assert!(draft.takes_key(at(20_900)));
        // What runs may ask for a password, wherever it is shown.
        draft.appeared();
        assert!(draft.takes_key(at(20_901)));
    }

    #[test]
    fn a_line_too_narrow_to_read_never_runs() {
        let start = Instant::now();
        let mut draft = Draft::new("brew install x");
        draft.painted(&screen(4, "brew install x"), start);
        assert!(!draft.takes_key(start + Duration::from_secs(60)));
        // Wrapped at any space, it still reads.
        draft.painted(&screen(80, "~ % brew   install  x"), start);
        assert!(draft.takes_key(start + Duration::from_secs(60)));
    }
}
