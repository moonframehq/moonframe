//! The `clock` native provider: what day it is, and timers for mods, which
//! have no clock of their own.
//!
//! `app.clock` is `{ today = "2026-12-24", day = 20811, zone = 3600 }`: the
//! user's own date, the days from 1970-01-01 to it, to count days with, and
//! the seconds their clock is ahead of UTC, to write a unix time as they read
//! it. It changes at midnight, and as the clocks or the time zone do, so a
//! view reading it draws about once a day.
//!
//! Messages:
//! - `{ stamp = <integer> }` answers once with `{ stamp, at }` in Unix seconds.
//! - `{ start = "<id>", seconds = 1500 }` starts one, in place of the one of
//!   that name. `{ start = "<id>", ends = <unix seconds> }` starts one that
//!   ends at a time told before: a mod picks its timer up again after a
//!   restart.
//! - `{ stop = "<id>" }` stops it.
//!
//! The mod hears `{ clock = "<id>", left, ends }` at the start and as `left`
//! changes: whole minutes, rounded up, then each second of the last one. It
//! hears `{ clock = "<id>", done = true }` at the end, with `late`, the
//! seconds since, when it ended while the app was closed or the machine
//! slept, and `{ clock = "<id>", stopped = true, left }` for a stop, `left`
//! then to the second. A refused message is answered `{ clock, error }`.
//!
//! One thread sleeps until the next of these. While a timer runs it sleeps a
//! minute at most, as its sleep stands still while the machine's does; with
//! none it sleeps until midnight, which the system's alarm tells, as it does a
//! new time zone ([`alarm`]).

use {
    crate::{Handle, Native, from_json, native::Origin, to_json},
    alarm::Alarm,
    chrono::{DateTime, Local, NaiveDate, NaiveTime, TimeDelta, TimeZone},
    moonframe_core::Data,
    serde_json::{Value, json},
    std::{
        sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
        time::{Duration, SystemTime, UNIX_EPOCH},
    },
};

mod alarm;

/// Timers a mod runs at once, over its instances and windows. There is no
/// limit over all mods, which one of them could use up for the others.
const MAX_TIMERS: usize = 16;
/// The longest name of a timer.
const MAX_ID: usize = 64;
/// The longest timer, a week.
const MAX_SECONDS: f64 = 7.0 * 24.0 * 3600.0;
/// The longest sleep with a timer: a machine that slept is noticed within it.
const LONGEST: f64 = 60.0;
/// Late by less than this is on time.
const LATE: f64 = 5.0;

/// Makes the provider, for the app's registry.
pub fn native() -> Box<dyn Native> {
    Box::new(Clock::default())
}

#[derive(Default)]
struct Clock {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    timers: Vec<Timer>,
    /// The alarm rang, or a message came, since the thread last looked.
    changed: bool,
    closed: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Timer {
    origin: Origin,
    owner: String,
    id: String,
    /// Unix seconds.
    ends: f64,
    /// What its mod was last told is left.
    told: Option<f64>,
}

impl Timer {
    fn is(&self, origin: Origin, owner: &str, id: &str) -> bool {
        self.origin == origin && self.owner == owner && self.id == id
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has the thread look at the time; whether there still is one.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn ring(&self) -> bool {
        let mut state = self.lock();
        state.changed = true;
        self.changed.notify_all();
        !state.closed
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.changed.notify_all();
    }
}

impl Native for Clock {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let (shared, host) = (Arc::clone(&self.shared), host.clone());
        std::thread::Builder::new()
            .name("clock".to_owned())
            .spawn(move || run(&shared, &host))
            .map(drop)
            .map_err(|error| format!("the clock cannot start: {error}"))
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if let Some(stamp) = message.get("stamp").and_then(Data::as_i64) {
            let reply = Data::map([("stamp", stamp.into()), ("at", Data::Number(now()))]);
            host.send_to_origin(host.origin(), from, reply);
            return;
        }
        let message = to_json(&message);
        let origin = host.origin();
        let mut state = self.shared.lock();
        let answer = if let Some(id) = message.get("start") {
            start(&mut state.timers, origin, from, id, &message, now())
        } else if let Some(id) = message["stop"].as_str() {
            stop(&mut state.timers, origin, from, id, now())
        } else {
            None
        };
        state.changed = true;
        drop(state);
        self.shared.changed.notify_all();
        if let Some(answer) = answer {
            tell(host, origin, from, &answer);
        }
    }
}

/// Starts a timer; what to answer when it can't. The thread says what is
/// left.
fn start(
    timers: &mut Vec<Timer>,
    origin: Origin,
    owner: &str,
    id: &Value,
    message: &Value,
    now: f64,
) -> Option<Value> {
    let refused = |why: &str| Some(json!({ "clock": id, "error": why }));
    let Some(id) = id
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= MAX_ID)
    else {
        return refused("a timer's name is 1 to 64 bytes of text");
    };
    let ends = match (message["seconds"].as_f64(), message["ends"].as_f64()) {
        (Some(seconds), None) if seconds > 0.0 => now + seconds,
        (None, Some(ends)) => ends,
        _ => return refused("a timer takes `seconds`, over 0, or `ends`"),
    };
    if ends - now > MAX_SECONDS {
        return refused("a timer lasts a week at most");
    }
    timers.retain(|timer| !timer.is(origin, owner, id));
    let running = timers
        .iter()
        .filter(|timer| module(&timer.owner) == module(owner))
        .count();
    if running >= MAX_TIMERS {
        return refused("this mod runs too many timers");
    }
    timers.push(Timer {
        origin,
        owner: owner.to_owned(),
        id: id.to_owned(),
        ends,
        told: None,
    });
    None
}

/// The mod an instance is of: `focus` for `focus#tea` and for
/// `focus/dial#tea`, a component it draws.
fn module(owner: &str) -> &str {
    owner.split(['#', '/']).next().unwrap_or(owner)
}

/// Stops a timer; says how long it had left.
fn stop(timers: &mut Vec<Timer>, origin: Origin, owner: &str, id: &str, now: f64) -> Option<Value> {
    let index = timers
        .iter()
        .position(|timer| timer.is(origin, owner, id))?;
    let left = (timers.remove(index).ends - now).max(0.0).ceil();
    Some(json!({ "clock": id, "stopped": true, "left": left }))
}

/// What a mod shows of `left` seconds: whole minutes, then the last one's
/// seconds.
fn shown(left: f64) -> f64 {
    if left > 60.0 {
        (left / 60.0).ceil() * 60.0
    } else {
        left.ceil()
    }
}

/// What the timers have to say at `now`, the ones that ended dropped, and
/// the seconds until one has more to say: none when none runs.
fn due(timers: &mut Vec<Timer>, now: f64) -> (Vec<(Origin, String, Value)>, Option<f64>) {
    let mut news = Vec::new();
    let mut next = LONGEST;
    timers.retain_mut(|timer| {
        let left = timer.ends - now;
        let mut say = |value| news.push((timer.origin, timer.owner.clone(), value));
        if left <= 0.0 {
            let mut done = json!({ "clock": timer.id, "done": true });
            if -left > LATE {
                done["late"] = json!((-left).round());
            }
            say(done);
            return false;
        }
        let shown = shown(left);
        if timer.told != Some(shown) {
            say(json!({ "clock": timer.id, "left": shown, "ends": timer.ends }));
            timer.told = Some(shown);
        }
        let step = if shown > 60.0 {
            60.0
        } else {
            1.0
        };
        next = next.min(left - (shown - step));
        true
    });
    (news, (!timers.is_empty()).then_some(next))
}

fn run(shared: &Arc<Shared>, host: &Handle) {
    let (mut published, mut alarm) = (None, Alarm::default());
    loop {
        let mut state = shared.lock();
        if state.closed {
            return;
        }
        state.changed = false;
        let (news, next) = due(&mut state.timers, now());
        drop(state);
        for (origin, owner, value) in news {
            tell(host, origin, &owner, &value);
        }
        let local = Local::now();
        let now_is = (local.date_naive(), local.offset().local_minus_utc());
        if published != Some(now_is) {
            host.publish_json(&date(now_is.0, now_is.1));
            published = Some(now_is);
        }
        let (midnight, now) = (midnight(&local), now());
        let longest = alarm.set(shared, midnight, now);
        #[allow(clippy::cast_precision_loss)]
        let left = midnight as f64 - now;
        // Never a busy loop: a timer's next moment may be a rounding away.
        let wait = next.unwrap_or(longest).min(left).max(0.01);
        let state = shared.lock();
        if state.closed || state.changed {
            continue;
        }
        drop(
            shared
                .changed
                .wait_timeout(state, Duration::from_secs_f64(wait)),
        );
    }
}

fn date(today: NaiveDate, zone: i32) -> Value {
    let day = today.signed_duration_since(NaiveDate::default()).num_days();
    json!({ "today": today.format("%Y-%m-%d").to_string(), "day": day, "zone": zone })
}

/// When the day after `now`'s starts, in unix seconds. Where the clocks go
/// forward at midnight itself, it starts later.
fn midnight<Z: TimeZone>(now: &DateTime<Z>) -> i64 {
    let zone = now.timezone();
    now.date_naive()
        .succ_opt()
        .map(|day| day.and_time(NaiveTime::MIN))
        .and_then(|start| {
            (0..4).find_map(|half| {
                let start = start + TimeDelta::minutes(30 * half);
                zone.from_local_datetime(&start).earliest()
            })
        })
        .map_or_else(|| now.timestamp() + 3600, |start| start.timestamp())
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64())
}

fn tell(host: &Handle, origin: Origin, to: &str, message: &Value) {
    if let Ok(message) = from_json(message) {
        host.send_to_origin(origin, to, message);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
