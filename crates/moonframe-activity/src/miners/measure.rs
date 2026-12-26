//! Measuring one signal again, to judge a change by what followed it.

use {
    super::{
        SLOW_FRAME_MS,
        findings::MIN_LAUNCHES,
        round2,
        tally::{Burst, LAUNCH_RITUAL_WINDOW_MS, PaletteMisses, SEQUENCE_WINDOW_MS, in_sequences},
    },
    crate::{Event, Via},
    std::collections::BTreeSet,
};

/// Fewer uses than this are too few to judge a rate by.
const MIN_USES: u64 = 3;

/// Re-measures a specific `signal_key` on events recorded after `since_ms`
/// (section 3.3: "Two weeks later the miners measure again").
///
/// Returns `Some(rate)` when enough post-change activity exists to judge.
pub fn measure_signal(events: &[Event], signal_key: &str, since_ms: i64) -> Option<f64> {
    let after: Vec<&Event> = events.iter().filter(|e| e.time_ms >= since_ms).collect();
    if after.is_empty() {
        return None;
    }
    if signal_key == "palette:miss" {
        let mut palette = PaletteMisses::default();
        after.iter().for_each(|event| palette.add(event));
        return Some(palette.count as f64);
    }
    let (signal, rest) = signal_key.split_once(':')?;
    if signal == "seq" {
        let (first, second) = rest.split_once('>')?;
        return sequence(&after, first.split_once(':')?, second.split_once(':')?);
    }
    let action = rest.split_once(':')?;
    match signal {
        "launch" => launch_ritual(&after, action),
        "mouse" => rate_of(&after, action, |event| match event.via {
            Via::Click => weight(event),
            _ => 0,
        }),
        "repeat" => Some(repeat_bursts(&after, action)),
        "slow" => rate_of(&after, action, |event| {
            u64::from(event.frame_ms.is_some_and(|ms| ms >= SLOW_FRAME_MS))
        }),
        _ => None,
    }
}

fn is(event: &Event, (module, msg_name): (&str, &str)) -> bool {
    event.module == module && event.msg_name == msg_name
}

fn weight(event: &Event) -> u64 {
    u64::from(event.count.max(1))
}

/// The part of `action`'s uses that `counted` gives.
fn rate_of(
    events: &[&Event],
    action: (&str, &str),
    counted: impl Fn(&Event) -> u64,
) -> Option<f64> {
    let (part, total) = events
        .iter()
        .filter(|event| is(event, action))
        .fold((0, 0), |(part, total), event| {
            (part + counted(event), total + weight(event))
        });
    (total >= MIN_USES).then(|| round2(part as f64 / total as f64))
}

/// The part of launches `action` soon followed.
fn launch_ritual(events: &[&Event], action: (&str, &str)) -> Option<f64> {
    let launches: Vec<i64> = events
        .iter()
        .filter(|event| is_launch(event))
        .map(|event| event.time_ms)
        .collect();
    if launches.len() < MIN_LAUNCHES {
        return None;
    }
    let seen: BTreeSet<usize> = events
        .iter()
        .filter(|event| is(event, action))
        .filter_map(|event| {
            let launch = launches.iter().rposition(|time| *time <= event.time_ms)?;
            let after = event.time_ms.saturating_sub(launches[launch]);
            (after <= LAUNCH_RITUAL_WINDOW_MS).then_some(launch)
        })
        .collect();
    Some(round2(seen.len() as f64 / launches.len() as f64))
}

fn is_launch(event: &Event) -> bool {
    event.via == Via::Window && event.msg_name == "window:launch"
}

fn repeat_bursts(events: &[&Event], action: (&str, &str)) -> f64 {
    let mut burst = Burst::default();
    events
        .iter()
        .filter(|event| is(event, action) && Burst::counts(event))
        .filter(|event| burst.add(event))
        .count() as f64
}

/// The part of `first`'s uses that `second` soon followed.
fn sequence(events: &[&Event], first: (&str, &str), second: (&str, &str)) -> Option<f64> {
    let mut starts = 0u64;
    let mut pairs = 0u64;
    let mut previous: Option<&Event> = None;
    for event in events {
        if is_launch(event) {
            previous = None;
            continue;
        }
        if !in_sequences(event) {
            continue;
        }
        if let Some(previous) = previous
            && first != second
            && is(previous, first)
            && is(event, second)
            && event.time_ms.saturating_sub(previous.time_ms) <= SEQUENCE_WINDOW_MS
        {
            pairs += 1;
        }
        if is(event, first) {
            starts += 1;
        }
        previous = Some(event);
    }
    (starts >= MIN_USES).then(|| round2(pairs as f64 / starts as f64))
}
