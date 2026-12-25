use std::time::Instant;

pub const REMOTE_OPS: usize = 1_000;
pub const LARGE_ITEMS: usize = 10_000;
pub const DAY_START_ITEMS: usize = 200;
pub const DAY_OPS: usize = 20_000;
pub const PEERS: usize = 3;
const RUNS: usize = 5;

pub struct Row {
    pub name: &'static str,
    pub value: String,
}

pub fn ms(name: &'static str, value: f64) -> Row {
    Row {
        name,
        value: format!("{value:.3} ms"),
    }
}

pub fn bytes(name: &'static str, value: usize) -> Row {
    Row {
        name,
        value: format!("{:.1} KiB", value as f64 / 1024.0),
    }
}

pub fn count(name: &'static str, value: usize) -> Row {
    Row {
        name,
        value: value.to_string(),
    }
}

/// The median of a few runs of `run`, which times its own part and returns
/// it in milliseconds.
pub fn median(mut run: impl FnMut() -> f64) -> f64 {
    let mut times: Vec<f64> = (0..RUNS).map(|_| run()).collect();
    times.sort_by(f64::total_cmp);
    times[RUNS / 2]
}

pub fn since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// What one edit of a day does to a shared list of `{ title, done }`.
pub enum Edit {
    Toggle(usize),
    Rename(usize, String),
    Insert(usize, String),
    Delete(usize),
    Move(usize, usize),
}

/// A fixed, seeded mix of edits, the same for both libraries.
pub struct Edits(u64);

impl Edits {
    pub fn new() -> Self {
        Self(0x9e37_79b9_7f4a_7c15)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// The next edit, by `peer`, on a list now `len` long.
    pub fn edit(&mut self, len: usize) -> (usize, Edit) {
        let peer = self.below(PEERS);
        let roll = self.below(100);
        let edit = match roll {
            _ if len == 0 => Edit::Insert(0, format!("stop {}", self.next() % 10_000)),
            0..40 => Edit::Toggle(self.below(len)),
            40..60 => Edit::Rename(self.below(len), format!("stop {}", self.next() % 10_000)),
            60..75 => Edit::Insert(
                self.below(len + 1),
                format!("stop {}", self.next() % 10_000),
            ),
            75..85 => Edit::Delete(self.below(len)),
            _ => Edit::Move(self.below(len), self.below(len)),
        };
        (peer, edit)
    }
}
