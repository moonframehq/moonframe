//! The patterns worth a memory, each judged from the [`Tally`].

use super::{
    Finding, FindingKind, FindingSize, round2, slug,
    tally::{Action, Tally},
};

/// Minimum launches needed before flagging a launch ritual.
pub(super) const MIN_LAUNCHES: usize = 3;
/// Minimum ratio of launches exhibiting an action to flag a launch ritual.
const LAUNCH_RITUAL_RATIO: f64 = 0.6;
/// Minimum bursts before a repeated action is friction.
const REPEAT_BURSTS_MIN: u64 = 2;
/// Minimum occurrences for a 2-gram sequence.
const SEQUENCE_MIN_COUNT: u64 = 5;
/// Minimum conditional probability P(B|A) for a 2-gram sequence.
const SEQUENCE_MIN_PROB: f64 = 0.6;
/// Minimum mouse clicks (with 0 keyboard triggers) to suggest a shortcut.
const MOUSE_FREQUENT_MIN: u64 = 10;
/// Minimum slow occurrences to flag a slow action.
const SLOW_ACTION_MIN: u64 = 3;
/// Minimum palette misses before surfacing as friction.
const PALETTE_MISS_MIN: u64 = 3;

/// Every finding in `tally`, the most confident first.
pub(super) fn all(tally: &Tally, app: &str) -> Vec<Finding> {
    let mut findings: Vec<Finding> = launch_rituals(tally, app)
        .chain(repeat_bursts(tally))
        .chain(mouse_only(tally))
        .chain(slow_actions(tally))
        .chain(sequences(tally))
        .chain(palette_misses(tally))
        .collect();
    findings.sort_by(|a, b| {
        b.confidence
            .total_cmp(&a.confidence)
            .then_with(|| a.name.cmp(&b.name))
    });
    findings
}

/// Actions done soon after most launches.
fn launch_rituals<'a>(tally: &'a Tally, app: &'a str) -> impl Iterator<Item = Finding> + 'a {
    let total_launches = tally.launches() as u64;
    tally
        .launch_actions
        .iter()
        .filter_map(move |(action, seen_launches)| {
            let (module, msg_name) = action;
            let seen = seen_launches.len() as u64;
            let ratio = seen as f64 / total_launches as f64;
            if seen < MIN_LAUNCHES as u64 || ratio < LAUNCH_RITUAL_RATIO {
                return None;
            }
            let confidence =
                (ratio * (1.0 - 1.0 / (total_launches as f64 + 1.5))).clamp(0.4, 0.98);
            Some(Finding {
                    name: slug(&format!("launch-{module}-{msg_name}")),
                    kind: FindingKind::Habit,
                    size: FindingSize::Small,
                    description: format!(
                        "runs `{msg_name}` in `{module}` within 15 s on {seen} of {total_launches} launches"
                    ),
                    body: format!(
                        "Shortly after launching `{app}`, the user triggers `{msg_name}` in `{module}` ({seen} of {total_launches} launches)."
                    ),
                    suggest: format!(
                        "Consider making the post-`{msg_name}` state the default on launch in `{module}`."
                    ),
                    seen,
                    of: total_launches,
                    since: tally.since(action),
                    confidence: round2(confidence),
                    signal_key: format!("launch:{module}:{msg_name}"),
                    baseline_rate: round2(ratio),
                })
        })
}

/// Friction: an action repeated quickly, as with a dead button or slow feedback.
fn repeat_bursts(tally: &Tally) -> impl Iterator<Item = Finding> {
    tally
        .repeat_bursts
        .iter()
        .filter(|(_, bursts)| **bursts >= REPEAT_BURSTS_MIN)
        .map(|(action, bursts)| {
            let (module, msg_name) = action;
            let confidence = (0.55 + (*bursts as f64 * 0.08)).min(0.95);
            Finding {
                name: slug(&format!("repeat-{module}-{msg_name}")),
                kind: FindingKind::Friction,
                size: FindingSize::Larger,
                description: format!(
                    "repeated `{msg_name}` in `{module}` 3+ times in 1 s ({bursts} bursts)"
                ),
                body: format!(
                    "The user rapidly repeated `{msg_name}` in `{module}` {bursts} times, suggesting missing feedback, lag, or an unresponsive control."
                ),
                suggest: format!(
                    "Inspect `{msg_name}` in `{module}` for latency or missing visual feedback."
                ),
                seen: *bursts,
                of: tally.actions
                    .get(action)
                    .map_or(*bursts, |a| a.total),
                since: tally.since(action),
                confidence: round2(confidence),
                signal_key: format!("repeat:{module}:{msg_name}"),
                baseline_rate: *bursts as f64,
            }
        })
}

/// Frequent actions only ever done with the mouse: shortcut candidates.
fn mouse_only(tally: &Tally) -> impl Iterator<Item = Finding> {
    tally
        .actions
        .iter()
        .filter(|(_, summary)| summary.clicks >= MOUSE_FREQUENT_MIN && summary.keys == 0)
        .map(|(action, summary)| {
            let confidence =
                (0.50 + ((summary.clicks - MOUSE_FREQUENT_MIN) as f64 * 0.02)).min(0.92);
            Finding {
                name: slug(&format!("shortcut-{}-{}", summary.module, summary.msg_name)),
                kind: FindingKind::Idea,
                size: FindingSize::Small,
                description: format!(
                    "clicked `{}` in `{}` {} times with no keyboard shortcut used",
                    summary.msg_name, summary.module, summary.clicks
                ),
                body: format!(
                    "The user frequently triggers `{}` in `{}` by mouse ({} clicks, 0 keyboard uses).",
                    summary.msg_name, summary.module, summary.clicks
                ),
                suggest: format!(
                    "Add or surface a keyboard shortcut for `{}` in `{}`.",
                    summary.msg_name, summary.module
                ),
                seen: summary.clicks,
                of: summary.total,
                since: tally.since(action),
                confidence: round2(confidence),
                signal_key: format!("mouse:{}:{}", summary.module, summary.msg_name),
                baseline_rate: 1.0,
            }
        })
}

fn slow_actions(tally: &Tally) -> impl Iterator<Item = Finding> {
    tally
        .actions
        .iter()
        .filter(|(_, summary)| summary.slow_count >= SLOW_ACTION_MIN)
        .map(|(action, summary)| {
            let ratio = summary.slow_count as f64 / summary.total.max(1) as f64;
            let confidence = (0.60 + (ratio * 0.35)).min(0.96);
            Finding {
                name: slug(&format!("slow-{}-{}", summary.module, summary.msg_name)),
                kind: FindingKind::Friction,
                size: FindingSize::Larger,
                description: format!(
                    "`{}` in `{}` was slow (>= 8 ms) {} of {} times (peak {:.1} ms)",
                    summary.msg_name,
                    summary.module,
                    summary.slow_count,
                    summary.total,
                    summary.max_frame_ms
                ),
                body: format!(
                    "Handling `{}` in `{}` exceeded the 120 Hz frame budget ({} slow frames, peak {:.1} ms).",
                    summary.msg_name, summary.module, summary.slow_count, summary.max_frame_ms
                ),
                suggest: format!(
                    "Optimize `{}` handling or view work in `{}` to stay under 8 ms.",
                    summary.msg_name, summary.module
                ),
                seen: summary.slow_count,
                of: summary.total,
                since: tally.since(action),
                confidence: round2(confidence),
                signal_key: format!("slow:{}:{}", summary.module, summary.msg_name),
                baseline_rate: round2(ratio),
            }
        })
}

/// Pairs of actions where the second mostly follows the first.
fn sequences(tally: &Tally) -> impl Iterator<Item = Finding> {
    tally
        .bigrams
        .iter()
        .filter_map(|((first, second), count)| sequence(tally, first, second, *count))
}

fn sequence(tally: &Tally, first: &Action, second: &Action, count: u64) -> Option<Finding> {
    let starts = tally.action_starts.get(first).copied().unwrap_or(1).max(1);
    let prob = count as f64 / starts as f64;
    if count < SEQUENCE_MIN_COUNT || prob < SEQUENCE_MIN_PROB {
        return None;
    }
    let confidence = (prob * (1.0 - 1.0 / (count as f64 + 2.0))).clamp(0.45, 0.95);
    Some(Finding {
        name: slug(&format!("seq-{}-{}-then-{}", first.0, first.1, second.1)),
        kind: FindingKind::Habit,
        size: FindingSize::Small,
        description: format!(
            "after `{}` ({}) follows with `{}` ({}) {} of {} times",
            first.1, first.0, second.1, second.0, count, starts
        ),
        body: format!(
            "Within 5 seconds of `{}` in `{}`, the user runs `{}` in `{}` ({} of {} times).",
            first.1, first.0, second.1, second.0, count, starts
        ),
        suggest: format!(
            "Consider combining `{}` + `{}` into one command or shortcut.",
            first.1, second.1
        ),
        seen: count,
        of: starts,
        since: tally.since(first),
        confidence: round2(confidence),
        signal_key: format!("seq:{}:{}>{}:{}", first.0, first.1, second.0, second.1),
        baseline_rate: round2(prob),
    })
}

fn palette_misses(tally: &Tally) -> Option<Finding> {
    let palette_misses = tally.palette.count;
    if palette_misses < PALETTE_MISS_MIN {
        return None;
    }
    let confidence = (0.50 + palette_misses as f64 * 0.08).min(0.90);
    Some(Finding {
        name: "palette-misses".to_owned(),
        kind: FindingKind::Friction,
        size: FindingSize::Small,
        description: format!(
            "dismissed the command palette after typing without picking ({palette_misses} times)"
        ),
        body: format!(
            "The user typed into the command palette and dismissed it without selecting a command {palette_misses} times."
        ),
        suggest: "Add clearer command labels or aliases in the command palette.".to_owned(),
        seen: palette_misses,
        of: palette_misses,
        since: tally.first_date.clone(),
        confidence: round2(confidence),
        signal_key: "palette:miss".to_owned(),
        baseline_rate: palette_misses as f64,
    })
}
