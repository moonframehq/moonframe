//! What the page shows of a span of time, as numbers and the times' names. How
//! numbers read, and the colors, are the page's own.

use {
    crate::{
        logs::{Agent, Logs, Reply, Turn},
        memory::Memory,
        store::{self, Store},
    },
    chrono::{DateTime, FixedOffset, Local, Utc},
    moonkit_tokens::{Range, Row, Span, Totals, UnixMillis},
    serde_json::{Value, json},
    std::{
        collections::{HashMap, HashSet},
        path::Path,
    },
};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const MB: i64 = 1_000_000;

pub(crate) fn now() -> i64 {
    Utc::now().timestamp_millis()
}

/// The user's offset from UTC now, in milliseconds.
pub(crate) fn offset() -> i64 {
    i64::from(Local::now().offset().local_minus_utc()) * 1000
}

/// ```text
/// { range,
///   agents = { { id, name, tokens } },
///   buckets = { { label, title, tokens = { one per agent }, turns } },
///   tokens = { new, cached, share?, before?, cost?, unpriced },
///   turns = { count, before?, median? },
///   memory = { now?, parts? = { agents, app, helpers }, peak?, at?, points = { agents, app, helpers }, titles,
///              labels = { { index, text } }, bands = { { from, to } } },
///   actions = { { module, name, count } } }, every one, the most used first
/// ```
///
/// `before` is what the span just before had, `median` milliseconds, and
/// memory megabytes.
pub(crate) fn write(
    range: Range,
    now: i64,
    offset: i64,
    logs: &mut Logs,
    store: &Store,
    activity: &Path,
) -> Result<Value, store::Error> {
    let span = Span::ending(range, UnixMillis(now), offset);
    let earlier = span.previous();
    logs.read(&store.chats()?, earlier.since().0);
    let clock = Clock::new(offset);
    let used = used(logs, &span, &earlier, clock);
    let memory = memory(store, &span, clock)?;
    let actions = moonframe_activity::most_used(activity, span.since().0);
    let actions = actions.unwrap_or_else(|error| {
        tracing::warn!("metrics: cannot read the activity log: {error}");
        Vec::new()
    });
    let actions: Vec<Value> = actions
        .iter()
        .map(|one| json!({ "module": one.module, "name": one.name, "count": one.count }))
        .collect();
    let mut page = used;
    page["range"] = range.as_str().into();
    page["memory"] = memory;
    page["actions"] = actions.into();
    Ok(page)
}

/// Names times as the user's clock has them.
#[derive(Clone, Copy)]
struct Clock(FixedOffset);

impl Clock {
    fn new(offset: i64) -> Self {
        let seconds = i32::try_from(offset / 1000).ok();
        let zone = seconds.and_then(FixedOffset::east_opt);
        Self(zone.unwrap_or_else(|| chrono::Offset::fix(&Utc)))
    }

    fn at(self, at: i64) -> DateTime<FixedOffset> {
        DateTime::from_timestamp_millis(at)
            .unwrap_or_default()
            .with_timezone(&self.0)
    }

    fn name(self, at: i64, format: &str) -> String {
        self.at(at).format(format).to_string()
    }
}

fn within(span: &Span, at: i64) -> bool {
    (span.since().0..=span.until().0).contains(&at)
}

/// The tokens and turns of `span`, and of the one just before where the logs
/// can be expected to go back that far: Claude Code keeps thirty days.
fn used(logs: &Logs, span: &Span, earlier: &Span, clock: Clock) -> Value {
    let compared = !matches!(span.range(), Range::Month | Range::Quarter);
    let (step, points) = (span.range().bucket().millis(), span.range().points());
    let place = |at: i64| usize::try_from((at - span.since().0) / step).unwrap_or_default();
    let count = usize::try_from(points).unwrap_or_default();
    let mut tokens = vec![vec![0_i64; Agent::ALL.len()]; count];
    let mut turns = vec![0_i64; count];
    let mut rows = Vec::new();
    let (mut tokens_before, mut turns_before) = (0_i64, 0_i64);
    let mut took = Vec::new();
    // A session carried on elsewhere has what came before it again: the same
    // replies, and turns that began at the same time. One of the two logs may
    // have been left before the turn ended.
    let mut seen = HashSet::new();
    let mut began: HashMap<(usize, i64), Option<i64>> = HashMap::new();

    for log in logs.iter() {
        let agent = Agent::ALL.iter().position(|agent| *agent == log.agent);
        let agent = agent.unwrap_or_default();
        for reply in log.replies() {
            if reply.id.as_deref().is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            if within(earlier, reply.at) {
                tokens_before = tokens_before.saturating_add(fresh(reply));
            } else if within(span, reply.at) {
                if let Some(bucket) = tokens.get_mut(place(reply.at)) {
                    bucket[agent] = bucket[agent].saturating_add(fresh(reply));
                }
                rows.push(row(log.agent, reply));
            }
        }
        for Turn { at, took: length } in log.turns() {
            let known = began.entry((agent, *at)).or_default();
            *known = (*known).max(*length);
        }
    }
    for ((_, at), length) in began {
        if within(earlier, at) {
            turns_before += 1;
        } else if within(span, at) {
            if let Some(bucket) = turns.get_mut(place(at)) {
                *bucket += 1;
            }
            took.extend(length);
        }
    }

    let totals = Totals::of(span, &rows);
    let (cached, processed) = (totals.tokens.cache_read, totals.processed);
    let agents: Vec<Value> = Agent::ALL
        .iter()
        .enumerate()
        .map(|(index, agent)| {
            let sum: i64 = tokens.iter().map(|bucket| bucket[index]).sum();
            json!({ "id": agent.id(), "name": agent.name(), "tokens": sum })
        })
        .collect();
    let (label, title) = match span.range() {
        Range::Day => ("%H:%M", "%A, %H:%M"),
        Range::Week => ("%a", "%A"),
        Range::Month | Range::Quarter => ("%-d %b", "%A, %-d %B"),
    };
    let buckets: Vec<Value> = (span.since().0..)
        .step_by(usize::try_from(step).unwrap_or(1))
        .zip(tokens.iter().zip(&turns))
        .map(|(at, (tokens, turns))| {
            json!({ "label": clock.name(at, label), "title": clock.name(at, title),
                    "tokens": tokens, "turns": turns })
        })
        .collect();
    took.sort_unstable();
    let before = |count: i64| Some(count).filter(|count| compared && *count > 0);
    let priced = processed > totals.unpriced;
    json!({
        "agents": agents,
        "buckets": buckets,
        "tokens": {
            "new": processed - cached,
            "cached": cached,
            "share": (processed > 0).then(|| cached as f64 / processed as f64),
            "before": before(tokens_before),
            "cost": priced.then(|| totals.cost.total()),
            "unpriced": totals.unpriced,
        },
        "turns": {
            "count": turns.iter().sum::<i64>(),
            "before": before(turns_before),
            "median": took.get(took.len() / 2),
        },
    })
}

/// What the model read for the first time, or wrote.
fn fresh(reply: &Reply) -> i64 {
    reply.tokens.processed() - reply.tokens.cache_read
}

fn row(agent: Agent, reply: &Reply) -> Row {
    Row {
        at: UnixMillis(reply.at),
        agent: agent.id().to_owned(),
        model: reply.model.to_string(),
        speed: reply.speed,
        tokens: reply.tokens,
        ..Row::default()
    }
}

/// The memory over `span`, one point for each part of it: the look that found
/// the most. A part with none is shaded: the app was closed or the computer slept, or
/// it is from before the plugin was turned on. The page draws two elements for
/// each point, so there are few: `metrics_frame_bench` times them.
fn memory(store: &Store, span: &Span, clock: Clock) -> Result<Value, store::Error> {
    let (since, until) = (span.since().0, span.until().0);
    let step = match span.range() {
        Range::Day => 30 * MINUTE,
        Range::Week => 4 * HOUR,
        Range::Month | Range::Quarter => 12 * HOUR,
    };
    let count = usize::try_from((until - since) / step + 1).unwrap_or(1);
    let mut slots: Vec<Option<Memory>> = vec![None; count];
    // A look is kept under the start of its five minutes.
    let looks = store.memory(since, until)?;
    for (at, look) in &looks {
        let place = usize::try_from((at - since) / step).unwrap_or_default();
        let Some(slot) = slots.get_mut(place) else {
            continue;
        };
        if slot.is_none_or(|most| look.total() > most.total()) {
            *slot = Some(*look);
        }
    }
    let peak = looks.iter().max_by_key(|(_, look)| look.total());
    let began = store.began()?.unwrap_or(until);

    let start = |index: usize| since + step * i64::try_from(index).unwrap_or_default();
    let format = match span.range() {
        Range::Day => "%H:%M",
        Range::Week => "%A, %H:%M",
        Range::Month | Range::Quarter => "%-d %B, %H:%M",
    };
    let titles: Vec<String> = slots
        .iter()
        .enumerate()
        .map(|(index, slot)| {
            let at = clock.name(start(index), format);
            match slot {
                Some(_) => at,
                None if start(index) + step <= began => format!("{at}, not recorded yet"),
                None => format!("{at}, not running"),
            }
        })
        .collect();
    let part = |of: fn(&Memory) -> i64| -> Vec<i64> {
        let points = slots.iter().map(|slot| slot.as_ref().map_or(0, of) / MB);
        points.collect()
    };
    Ok(json!({
        "now": looks.last().map(|(_, look)| look.total() / MB),
        "parts": looks.last().map(|(_, look)| json!({
            "agents": look.agents / MB, "app": look.app / MB, "helpers": look.helpers / MB,
        })),
        "peak": peak.map(|(_, look)| look.total() / MB),
        "at": peak.map(|(at, _)| clock.name(*at, match span.range() {
            Range::Day => "%H:%M",
            Range::Week => "%A",
            Range::Month | Range::Quarter => "%-d %B",
        })),
        "points": {
            "agents": part(|look| look.agents),
            "app": part(|look| look.app),
            "helpers": part(|look| look.helpers),
        },
        "titles": titles,
        "labels": labels(span, step, count, clock),
        "bands": bands(&slots),
    }))
}

/// The names under the memory: hours of a day, days of longer spans in the
/// middle of each.
fn labels(span: &Span, step: i64, count: usize, clock: Clock) -> Vec<Value> {
    let (every, first, format) = match span.range() {
        Range::Day => (4 * HOUR, 0, "%H:%M"),
        Range::Week => (DAY, DAY / 2, "%a"),
        Range::Month | Range::Quarter => (5 * DAY, 2 * DAY + DAY / 2, "%-d %b"),
    };
    (0..)
        .map(|index| first + every * index)
        .map(|after| (usize::try_from(after / step).unwrap_or(count), after))
        .take_while(|(place, _)| *place < count)
        .map(|(place, after)| {
            json!({ "index": place + 1, "text": clock.name(span.since().0 + after, format) })
        })
        .collect()
}

/// Where nothing was looked at, first and last point, counted from one.
fn bands(slots: &[Option<Memory>]) -> Vec<Value> {
    let mut bands: Vec<(usize, usize)> = Vec::new();
    for (index, slot) in slots.iter().enumerate() {
        if slot.is_some() {
            continue;
        }
        match bands.last_mut() {
            Some((_, to)) if *to == index => *to = index + 1,
            _ => bands.push((index + 1, index + 1)),
        }
    }
    bands
        .iter()
        .map(|(from, to)| json!({ "from": from, "to": to }))
        .collect()
}
