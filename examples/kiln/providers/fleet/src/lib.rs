//! Kiln's sandboxes: SAMPLE data, simulated here. About 125 sandboxes a
//! second are created, start within half a second, run for a few seconds and
//! go, each in a slot of a grid of 1,000.
//!
//! Publishes `app.fleet`:
//!   live       false while the view is paused on a moment
//!   can_back   whether an earlier moment is kept
//!   at         the moment shown, seconds since 1970
//!   range      seconds the figures cover: 60, 300 or 900
//!   active, starting, running, stopping, created, stopped, failed   counts
//!   rate, peak created in the last whole second, and the most in one
//!   concurrent, total   curves over the range, oldest first
//!   seconds    created in each of the last seconds
//!   buckets    { start, step, values }: created per `step` seconds
//!   columns    squares in a row of the grid
//!   cells      one letter per slot: `.` empty, `n` just created,
//!              `t` `s` starting, `a` to `d` running, `x` `y` stopping
//!   picked     the slot of the sandbox picked in the table, from 1
//!   pick       that sandbox's id
//!   filter, query   what `rows` is narrowed to
//!   rows       { id, created, ready (ms), life (s), status }, newest first
//!              (a sample of them while nothing narrows it)
//!
//! Hears: "pause" (or go on), "back", "forward", "live", { range },
//! { filter }, { msg = "query", value }, { pick = id }, { stop = id }.

wit_bindgen::generate!({ path: "wit/provider.wit", world: "provider" });

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

const COLUMNS: usize = 50;
const SLOTS: usize = COLUMNS * 20;
/// Seconds a bar of the history covers.
const BUCKET: i64 = 3;
/// Bars kept: the longest range, and what rewinding needs before it.
const BUCKETS: usize = 420;
/// Seconds shown by the per-second bars, and seconds that can be rewound.
const SECONDS: usize = 28;
const REWIND: usize = 300;
/// Moments a step back or forward crosses, one a second.
const STEP: usize = 5;
/// The provider's `interval`.
const TICK: f64 = 0.25;
const ROWS: usize = 14;
/// Unfiltered, the table lists one in this many: at 125 a second the newest
/// fourteen would all still be starting.
const ONE_IN: usize = 9;
/// Rows a kept moment holds of each status, for filters to choose from.
const KEPT_ROWS: usize = 60;
/// Sandboxes remembered once gone.
const ENDED: usize = 400;
/// A longer sleep than this starts the simulation over.
const GAP: f64 = 3.0;

struct Fleet;

struct Random(u64);

impl Random {
    /// A float in `[0, 1)` (SplitMix64).
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + self.next() * (high - low)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Starting,
    Running,
    Stopping,
    Stopped,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Status::Starting => "starting",
            Status::Running => "running",
            Status::Stopping => "stopping",
            Status::Stopped => "stopped",
        }
    }
}

#[derive(Clone, Copy)]
struct Sandbox {
    id: u32,
    created: f64,
    ready: f64,
    stop: f64,
    gone: f64,
    shade: u8,
}

impl Sandbox {
    fn status(&self, now: f64) -> Status {
        if now >= self.gone {
            return Status::Stopped;
        }
        if now >= self.stop {
            return Status::Stopping;
        }
        if now >= self.ready {
            return Status::Running;
        }
        Status::Starting
    }

    fn cell(&self, now: f64) -> char {
        let age = now - self.created;
        match self.status(now) {
            Status::Starting if age < 0.12 => 'n',
            Status::Starting if age < 0.3 => 't',
            Status::Starting => 's',
            Status::Running => self.shade as char,
            _ if self.shade.is_multiple_of(2) => 'x',
            _ => 'y',
        }
    }

    fn matches(&self, now: f64, filter: &str, query: &str) -> bool {
        if filter != "all" && self.status(now).name() != filter {
            return false;
        }
        query.is_empty() || name(self.id).contains(query)
    }

    fn row(&self, now: f64) -> Value {
        let ready = (now >= self.ready).then(|| ((self.ready - self.created) * 1000.0).round());
        let end = now.min(self.stop);
        let life = ready.map(|_| ((end - self.created) * 100.0).round() / 100.0);
        json!({
            "id": name(self.id),
            "created": self.created.floor(),
            "ready": ready,
            "life": life,
            "status": self.status(now).name(),
        })
    }
}

fn name(id: u32) -> String {
    format!("sandbox-{id:08x}")
}

/// One moment of the fleet, as the view shows it.
struct Moment {
    now: f64,
    cells: String,
    ids: Vec<u32>,
    starting: usize,
    running: usize,
    stopping: usize,
    /// Created so far in the bucket and the second it falls in.
    partial: u32,
    rows: Vec<Sandbox>,
}

/// A run of counts, the last one at `end`.
struct Series {
    end: i64,
    values: VecDeque<u32>,
    keep: usize,
}

impl Series {
    fn push_until(&mut self, end: i64) {
        while self.end < end {
            self.end += 1;
            self.values.push_back(0);
        }
        while self.values.len() > self.keep {
            self.values.pop_front();
        }
    }

    fn add(&mut self) {
        if let Some(last) = self.values.back_mut() {
            *last += 1;
        }
    }

    /// The `count` values up to `end`, oldest first.
    fn last(&self, end: i64, count: usize) -> Vec<u32> {
        let after = (self.end - end).max(0) as usize;
        let to = self.values.len().saturating_sub(after);
        let from = to.saturating_sub(count);
        self.values.range(from..to).copied().collect()
    }
}

struct State {
    random: Random,
    now: f64,
    slots: Vec<Option<Sandbox>>,
    ended: VecDeque<Sandbox>,
    /// Created each second, on average.
    rate: f64,
    owed: f64,
    created: Series,
    active: Series,
    seconds: Series,
    moments: VecDeque<Moment>,
    /// The kept moment shown while paused.
    pinned: Option<usize>,
    range: i64,
    filter: String,
    query: String,
    pick: Option<u32>,
    /// The sandboxes listed, chosen once a second so rows can be read.
    listed: Vec<u32>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn clock() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64())
}

fn second_of(now: f64) -> i64 {
    now.floor() as i64
}

fn bucket_of(now: f64) -> i64 {
    second_of(now).div_euclid(BUCKET)
}

/// The rate `ago` seconds before launch: flat, then climbing over the last
/// five minutes.
fn rate_before(ago: f64) -> f64 {
    let climb = (1.0 - ago / 300.0).clamp(0.0, 1.0);
    52.0 + 73.0 * climb + 6.0 * (ago / 17.0).sin()
}

impl State {
    fn new(now: f64) -> Self {
        let mut random = Random(now.to_bits());
        let mut created = VecDeque::new();
        let mut active = VecDeque::new();
        for index in (0..BUCKETS).rev() {
            let rate = rate_before((index as i64 * BUCKET) as f64);
            let noise = random.between(0.86, 1.14);
            created.push_back((rate * BUCKET as f64 * noise) as u32);
            active.push_back((rate * 6.6 * random.between(0.98, 1.02)) as u32);
        }
        let mut seconds: VecDeque<u32> = (0..SECONDS + REWIND)
            .rev()
            .map(|ago| (rate_before(ago as f64) * random.between(0.84, 1.16)) as u32)
            .collect();
        // The bar and the second launch falls in have only begun.
        let begun = now.rem_euclid(BUCKET as f64) / BUCKET as f64;
        for (series, begun) in [(&mut created, begun), (&mut seconds, now.fract())] {
            if let Some(last) = series.back_mut() {
                *last = (f64::from(*last) * begun) as u32;
            }
        }
        let mut state = Self {
            random,
            now: now - 40.0,
            slots: vec![None; SLOTS],
            ended: VecDeque::new(),
            rate: 125.0,
            owed: 0.0,
            created: Series {
                end: bucket_of(now),
                values: created,
                keep: BUCKETS,
            },
            active: Series {
                end: bucket_of(now),
                values: active,
                keep: BUCKETS,
            },
            seconds: Series {
                end: second_of(now),
                values: seconds,
                keep: SECONDS + REWIND,
            },
            moments: VecDeque::new(),
            pinned: None,
            range: 300,
            filter: "all".into(),
            query: String::new(),
            pick: None,
            listed: Vec::new(),
        };
        // Forty seconds unseen fill the grid; the made-up history has them.
        while state.now + TICK < now {
            let next = state.now + TICK;
            state.live(next, false);
        }
        state.now = now;
        state.moments.push_back(state.moment(true));
        state.choose();
        state
    }

    /// Catches up with the clock, in steps short enough that what happened
    /// is counted in the second it happened in.
    fn advance(&mut self, now: f64) {
        if now - self.now > GAP || now < self.now {
            let (range, filter, query) = (
                self.range,
                std::mem::take(&mut self.filter),
                std::mem::take(&mut self.query),
            );
            *self = Self::new(now);
            (self.range, self.filter, self.query) = (range, filter, query);
            self.choose();
            return;
        }
        while now - self.now > TICK * 1.5 {
            self.step(self.now + TICK);
        }
        self.step(now);
    }

    fn step(&mut self, now: f64) {
        let before = second_of(self.now);
        self.created.push_until(bucket_of(now));
        self.active.push_until(bucket_of(now));
        self.seconds.push_until(second_of(now));
        self.live(now, true);
        let count = self.slots.iter().flatten().count() as u32;
        if let Some(last) = self.active.values.back_mut() {
            *last = count;
        }
        if second_of(now) == before {
            return;
        }
        let moment = self.moment(true);
        self.moments.push_back(moment);
        if self.moments.len() > REWIND {
            self.moments.pop_front();
            self.pinned = self.pinned.map(|at| at.saturating_sub(1));
        }
        self.choose();
    }

    /// Ends what is over and creates what is due, up to `now`.
    fn live(&mut self, now: f64, counted: bool) {
        let elapsed = now - self.now;
        for slot in &mut self.slots {
            if let Some(sandbox) = slot.filter(|sandbox| now >= sandbox.gone) {
                self.ended.push_front(sandbox);
                *slot = None;
            }
        }
        self.ended.truncate(ENDED);
        self.rate += (125.0 - self.rate) * 0.02 + self.random.between(-1.5, 1.5);
        self.owed += self.rate * elapsed * self.random.between(0.8, 1.2);
        let mut slot = 0;
        while self.owed >= 1.0 {
            self.owed -= 1.0;
            while slot < SLOTS && self.slots[slot].is_some() {
                slot += 1;
            }
            if slot == SLOTS {
                break;
            }
            let created = now - self.random.next() * elapsed;
            self.slots[slot] = Some(self.create(created));
            if counted {
                self.created.add();
                self.seconds.add();
            }
        }
        self.now = now;
    }

    fn create(&mut self, created: f64) -> Sandbox {
        let ready = created + self.random.between(0.3, 0.64);
        // Most run for seconds, one in eight for much longer.
        let mean = if self.random.next() < 0.12 {
            17.5
        } else {
            3.8
        };
        let stop = ready + 0.4 - mean * (1.0 - self.random.next()).ln();
        let shade = match self.random.next() {
            x if x < 0.5 => b'a',
            x if x < 0.86 => b'b',
            x if x < 0.95 => b'c',
            _ => b'd',
        };
        Sandbox {
            id: (self.random.next() * f64::from(u32::MAX)) as u32,
            created,
            ready,
            stop,
            gone: stop + self.random.between(0.15, 0.36),
            shade,
        }
    }

    fn moment(&self, keep_rows: bool) -> Moment {
        let now = self.now;
        let mut cells = String::with_capacity(SLOTS);
        let mut ids = Vec::with_capacity(SLOTS);
        let mut counts = [0; 3];
        for slot in &self.slots {
            let Some(sandbox) = slot else {
                cells.push('.');
                ids.push(0);
                continue;
            };
            counts[(sandbox.status(now) as usize).min(2)] += 1;
            cells.push(sandbox.cell(now));
            ids.push(sandbox.id);
        }
        Moment {
            now,
            cells,
            ids,
            starting: counts[0],
            running: counts[1],
            stopping: counts[2],
            partial: self.created.values.back().copied().unwrap_or(0),
            rows: if keep_rows {
                self.sample()
            } else {
                Vec::new()
            },
        }
    }

    /// The newest few of each status.
    fn sample(&self) -> Vec<Sandbox> {
        let mut taken = [0; 4];
        self.newest()
            .into_iter()
            .filter(|sandbox| {
                let count = &mut taken[sandbox.status(self.now) as usize];
                *count += 1;
                *count <= KEPT_ROWS
            })
            .collect()
    }

    /// Every sandbox known, newest first.
    fn newest(&self) -> Vec<Sandbox> {
        let mut all: Vec<Sandbox> = self
            .slots
            .iter()
            .flatten()
            .chain(&self.ended)
            .copied()
            .collect();
        all.sort_by(|a, b| b.created.total_cmp(&a.created));
        all
    }

    fn choose(&mut self) {
        self.listed = self
            .newest()
            .iter()
            .filter(|sandbox| sandbox.matches(self.now, &self.filter, &self.query))
            .step_by(self.every())
            .take(ROWS)
            .map(|sandbox| sandbox.id)
            .collect();
    }

    fn every(&self) -> usize {
        if self.filter == "all" && self.query.is_empty() {
            return ONE_IN;
        }
        1
    }

    fn find(&self, id: u32) -> Option<&Sandbox> {
        self.slots
            .iter()
            .flatten()
            .chain(&self.ended)
            .find(|sandbox| sandbox.id == id)
    }

    fn out(&self) -> String {
        if let Some(moment) = self.pinned.and_then(|at| self.moments.get(at)) {
            let rows = moment
                .rows
                .iter()
                .filter(|sandbox| sandbox.matches(moment.now, &self.filter, &self.query))
                .step_by(self.every())
                .take(ROWS)
                .map(|sandbox| sandbox.row(moment.now))
                .collect();
            return self.shape(moment, rows);
        }
        let rows = self
            .listed
            .iter()
            .filter_map(|id| self.find(*id))
            .map(|sandbox| sandbox.row(self.now))
            .collect();
        self.shape(&self.moment(false), rows)
    }

    fn shape(&self, moment: &Moment, rows: Vec<Value>) -> String {
        let active = moment.starting + moment.running + moment.stopping;
        let end = bucket_of(moment.now);
        let count = (self.range / BUCKET) as usize;
        let mut created = self.created.last(end, count);
        if let Some(last) = created.last_mut() {
            *last = moment.partial;
        }
        let mut concurrent = self.active.last(end, count);
        if let Some(last) = concurrent.last_mut() {
            *last = active as u32;
        }
        let total: u32 = created.iter().sum();
        let mut sum = 0;
        let curve: Vec<u32> = created
            .iter()
            .map(|value| {
                sum += value;
                sum
            })
            .collect();
        // At most a hundred bars: a longer range adds up neighbours, on
        // boundaries that stay put as time passes.
        let every = count.div_ceil(100);
        let first = end - created.len() as i64 + 1;
        let start = first.div_euclid(every as i64);
        let mut bars = vec![0; (end.div_euclid(every as i64) - start + 1) as usize];
        for (index, value) in created.iter().enumerate() {
            bars[((first + index as i64).div_euclid(every as i64) - start) as usize] += value;
        }
        let seconds = self.seconds.last(second_of(moment.now) - 1, SECONDS);
        let picked = self
            .pick
            .and_then(|id| moment.ids.iter().position(|slot| *slot == id));
        json!({
            "live": self.pinned.is_none(),
            "can_back": self.pinned.unwrap_or(self.moments.len()) > 0,
            "at": moment.now.floor(),
            "range": self.range,
            "active": active,
            "starting": moment.starting,
            "running": moment.running,
            "stopping": moment.stopping,
            "created": total,
            "stopped": (total as usize).saturating_sub(active),
            "failed": 0,
            "rate": seconds.last(),
            "peak": seconds.iter().max(),
            "concurrent": thin(&concurrent),
            "total": thin(&curve),
            "seconds": seconds,
            "buckets": {
                "start": start * every as i64 * BUCKET,
                "step": every as i64 * BUCKET,
                "values": bars,
            },
            "columns": COLUMNS,
            "cells": moment.cells,
            "picked": picked.map(|index| index + 1),
            "pick": self.pick.map(name),
            "filter": self.filter,
            "query": self.query,
            "rows": rows,
        })
        .to_string()
    }

    fn receive(&mut self, message: &Value) {
        let word = message
            .as_str()
            .or_else(|| message.get("msg").and_then(Value::as_str));
        match word {
            Some("pause") if self.pinned.is_some() => self.pinned = None,
            Some("pause") => {
                self.moments.push_back(self.moment(true));
                self.pinned = Some(self.moments.len() - 1);
            },
            Some("live") => self.pinned = None,
            Some("back") => {
                let at = self.pinned.unwrap_or(self.moments.len());
                self.pinned = Some(at.saturating_sub(STEP));
            },
            Some("forward") => {
                self.pinned = self
                    .pinned
                    .map(|at| at + STEP)
                    .filter(|at| *at < self.moments.len());
            },
            Some("query") => {
                let text = message.get("value").and_then(Value::as_str).unwrap_or("");
                self.query = text.trim().to_lowercase();
            },
            _ => {},
        }
        if let Some(range) = message.get("range").and_then(Value::as_f64) {
            self.range = [60, 300, 900]
                .into_iter()
                .find(|known| *known == range as i64)
                .unwrap_or(300);
        }
        if let Some(filter) = message.get("filter").and_then(Value::as_str) {
            self.filter = filter.to_owned();
        }
        if let Some(id) = message.get("pick").and_then(id_of) {
            self.pick = (self.pick != Some(id)).then_some(id);
        }
        if let Some(id) = message.get("stop").and_then(id_of) {
            let now = self.now;
            for sandbox in self
                .slots
                .iter_mut()
                .flatten()
                .filter(|sandbox| sandbox.id == id)
            {
                sandbox.ready = sandbox.ready.min(now);
                sandbox.stop = sandbox.stop.min(now);
                sandbox.gone = sandbox.gone.min(now + 0.6);
            }
            // The row stays while it goes.
            return;
        }
        self.choose();
    }
}

fn id_of(value: &Value) -> Option<u32> {
    u32::from_str_radix(value.as_str()?.strip_prefix("sandbox-")?, 16).ok()
}

/// About fifty points of a curve, the last one always kept.
fn thin(values: &[u32]) -> Vec<u32> {
    let every = values.len().div_ceil(50).max(1);
    let mut points: Vec<u32> = values.iter().rev().step_by(every).copied().collect();
    points.reverse();
    points
}

impl Guest for Fleet {
    fn start(_settings: String) -> Result<(), String> {
        STATE.with_borrow_mut(|state| *state = Some(State::new(clock())));
        Ok(())
    }

    fn tick() -> Option<String> {
        STATE.with_borrow_mut(|state| {
            let state = state.as_mut()?;
            state.advance(clock());
            // Paused, the view stays as it is and draws nothing.
            state.pinned.is_none().then(|| state.out())
        })
    }

    fn receive(message: String) -> Option<String> {
        STATE.with_borrow_mut(|state| {
            let state = state.as_mut()?;
            state.advance(clock());
            if let Ok(message) = serde_json::from_str::<Value>(&message) {
                state.receive(&message);
            }
            Some(state.out())
        })
    }
}

export!(Fleet);

#[cfg(test)]
mod tests {
    use super::*;

    const START: f64 = 1_800_000_000.0;

    fn fleet(seconds: usize) -> State {
        let mut state = State::new(START);
        for tick in 1..=seconds * 4 {
            state.advance(START + tick as f64 * TICK);
        }
        state
    }

    fn shown(state: &State) -> Value {
        serde_json::from_str(&state.out()).unwrap()
    }

    #[test]
    fn the_cells_agree_with_the_counts() {
        let state = fleet(20);
        let out = shown(&state);
        let cells = out["cells"].as_str().unwrap();
        let taken = cells.chars().filter(|cell| *cell != '.').count();
        assert_eq!(cells.len(), SLOTS);
        assert_eq!(out["active"], taken);
        assert!((600..SLOTS).contains(&taken), "{taken} sandboxes");
    }

    #[test]
    fn a_late_tick_spreads_over_the_seconds_it_missed() {
        let mut state = fleet(20);
        state.advance(START + 22.5);
        assert!(shown(&state)["peak"].as_u64().unwrap() < 200);
    }

    #[test]
    fn pausing_holds_a_moment_and_forward_returns_to_now() {
        let mut state = fleet(30);
        state.receive(&json!("back"));
        let then = shown(&state);
        assert_eq!(then["live"], false);
        state.advance(START + 31.0);
        assert_eq!(shown(&state)["cells"], then["cells"]);
        state.receive(&json!("back"));
        assert!(shown(&state)["at"].as_f64() < then["at"].as_f64());
        for _ in 0..3 {
            state.receive(&json!("forward"));
        }
        assert_eq!(shown(&state)["live"], true);
    }

    #[test]
    fn rows_follow_the_filter_and_a_stopped_one_goes() {
        let mut state = fleet(20);
        state.receive(&json!({ "filter": "running" }));
        let out = shown(&state);
        let rows = out["rows"].as_array().unwrap();
        assert!(rows.iter().all(|row| row["status"] == "running"));
        let id = rows[0]["id"].clone();
        state.receive(&json!({ "msg": "query", "value": id }));
        assert_eq!(shown(&state)["rows"].as_array().unwrap().len(), 1);
        state.receive(&json!({ "pick": id }));
        assert!(shown(&state)["picked"].is_u64());
        state.receive(&json!({ "stop": id }));
        assert_eq!(shown(&state)["rows"][0]["status"], "stopping");
        state.advance(START + 21.0);
        assert!(shown(&state)["picked"].is_null());
    }

    #[test]
    fn every_range_fits_a_hundred_bars_or_so() {
        let mut state = fleet(5);
        for range in [60, 300, 900] {
            state.receive(&json!({ "range": range }));
            let out = shown(&state);
            let bars = out["buckets"]["values"].as_array().unwrap();
            let sum: u64 = bars.iter().filter_map(Value::as_u64).sum();
            assert!(bars.len() <= 101, "{} bars", bars.len());
            assert_eq!(out["created"], sum);
        }
    }
}
