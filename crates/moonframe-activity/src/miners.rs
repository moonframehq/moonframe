//! Deterministic, model-free Rust miners over raw activity events.
//!
//! Miners run off the main thread when the user is idle (after 60 s without
//! input, at most hourly) or on demand from the devtools Activity tab. They
//! turn raw events into durable aggregates (kept beyond the 30-day raw
//! retention window) and structured candidate [`Finding`]s for memory files.

use {
    crate::{Event, Via, writer::DAY_MS},
    chrono::{DateTime, Utc},
    serde::{Deserialize, Serialize},
    std::collections::{BTreeMap, BTreeSet},
};

/// Minimum identical events within [`REPEAT_WINDOW_MS`] to flag a repeat burst.
const REPEAT_THRESHOLD: usize = 3;
/// Time window for a repeat-click / stuck-control burst.
const REPEAT_WINDOW_MS: i64 = 1_000;
/// Window after `window:launch` considered a launch ritual.
const LAUNCH_RITUAL_WINDOW_MS: i64 = 15_000;
/// Minimum launches needed before flagging a launch ritual.
const MIN_LAUNCHES: usize = 3;
/// Minimum ratio of launches exhibiting an action to flag a launch ritual.
const LAUNCH_RITUAL_RATIO: f64 = 0.6;
/// Maximum gap between consecutive actions in a 2-gram sequence.
const SEQUENCE_WINDOW_MS: i64 = 5_000;
/// Minimum occurrences for a 2-gram sequence.
const SEQUENCE_MIN_COUNT: usize = 5;
/// Minimum conditional probability P(B|A) for a 2-gram sequence.
const SEQUENCE_MIN_PROB: f64 = 0.6;
/// Minimum mouse clicks (with 0 keyboard triggers) to suggest a shortcut.
const MOUSE_FREQUENT_MIN: u64 = 10;
/// Slow frame threshold in milliseconds (matches `moonframe_core::perf::SLOW`).
pub const SLOW_FRAME_MS: f32 = 8.0;
/// Minimum slow occurrences to flag a slow action.
const SLOW_ACTION_MIN: u64 = 3;
/// Minimum palette misses before surfacing as friction.
const PALETTE_MISS_MIN: u64 = 3;

/// One durable aggregate row saved in `activity.sqlite`'s `aggregates` table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AggregateRecord {
    pub key: String,
    pub kind: String,
    pub app: String,
    pub payload: String,
    pub updated_at: i64,
}

/// Kind of candidate finding produced by the deterministic miners.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    // keep-sorted start
    Friction,
    Habit,
    Idea,
    Preference,
    // keep-sorted end
}

impl FindingKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Friction => "friction",
            Self::Habit => "habit",
            Self::Idea => "idea",
            Self::Preference => "preference",
        }
    }
}

/// Estimated change size for a finding (section 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingSize {
    // keep-sorted start
    Larger,
    Setting,
    Small,
    // keep-sorted end
}

impl FindingSize {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Larger => "larger",
            Self::Setting => "setting",
            Self::Small => "small",
        }
    }
}

/// A deterministic pattern discovered by the miners.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// Stable slug, e.g. `launch-shell-toggle-left`.
    pub name: String,
    pub kind: FindingKind,
    pub size: FindingSize,
    pub description: String,
    pub body: String,
    pub suggest: String,
    pub seen: u64,
    pub of: u64,
    pub since: String,
    pub confidence: f64,
    /// Machine-readable signal identifier for outcome re-measurement.
    pub signal_key: String,
    /// Baseline rate (0.0..=1.0 or occurrences per day) at discovery time.
    pub baseline_rate: f64,
}

/// Output of one mining pass over an app's events.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MinedReport {
    pub app: String,
    pub mined_at: i64,
    pub event_count: usize,
    pub launch_count: usize,
    pub findings: Vec<Finding>,
    pub top_actions: Vec<ActionSummary>,
    pub aggregates: Vec<AggregateRecord>,
}

/// Summary count for one `(module, msg_name)` action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionSummary {
    pub module: String,
    pub msg_name: String,
    pub clicks: u64,
    pub keys: u64,
    pub menus: u64,
    pub total: u64,
    pub slow_count: u64,
    pub max_frame_ms: f32,
}

/// Runs all deterministic miners over chronologically sorted `events` for `app`.
pub fn mine(events: &[Event], app: &str, now_ms: i64) -> MinedReport {
    let mut report = MinedReport {
        app: app.to_owned(),
        mined_at: now_ms,
        event_count: events.len(),
        ..MinedReport::default()
    };
    if events.is_empty() {
        return report;
    }

    let first_date = format_date(events[0].time_ms);
    let mut actions: BTreeMap<(String, String), ActionSummary> = BTreeMap::new();
    let mut repeat_bursts: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut launch_times: Vec<i64> = Vec::new();
    let mut launch_actions: BTreeMap<(String, String), BTreeSet<usize>> = BTreeMap::new();
    let mut first_seen: BTreeMap<(String, String), i64> = BTreeMap::new();
    let mut bigrams: BTreeMap<((String, String), (String, String)), u64> = BTreeMap::new();
    let mut action_starts: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut palette_misses: u64 = 0;
    let mut agent_undos: u64 = 0;
    let mut agent_starts: u64 = 0;

    // Sliding window of recent identical actions for repeat detection.
    let mut recent_same: BTreeMap<(String, String), Vec<i64>> = BTreeMap::new();
    let mut prev_user_action: Option<(i64, String, String)> = None;
    let mut palette_typed_at: Option<i64> = None;

    for event in events {
        if event.via == Via::Window && event.msg_name == "window:launch" {
            launch_times.push(event.time_ms);
            prev_user_action = None;
            continue;
        }
        if event.via == Via::System {
            if event.msg_name == "acp:start" {
                agent_starts += 1;
            } else if matches!(
                event.msg_name.as_str(),
                "acp:undo" | "acp:undone" | "history:undo"
            ) {
                agent_undos += 1;
            }
            continue;
        }
        if event.via == Via::Window {
            continue;
        }

        // Palette miss detection: typing in palette followed by escape/dismiss.
        if is_palette_event(event) {
            if event.via == Via::Type {
                palette_typed_at = Some(event.time_ms);
            } else if matches!(
                event.msg_name.as_str(),
                "escape" | "dismiss" | "close" | "cancel"
            ) && let Some(typed_at) = palette_typed_at.take()
                && event.time_ms.saturating_sub(typed_at) <= 15_000
            {
                palette_misses += 1;
            } else {
                palette_typed_at = None;
            }
        }

        let key = (event.module.clone(), event.msg_name.clone());
        first_seen.entry(key.clone()).or_insert(event.time_ms);
        let entry = actions.entry(key.clone()).or_insert_with(|| ActionSummary {
            module: event.module.clone(),
            msg_name: event.msg_name.clone(),
            clicks: 0,
            keys: 0,
            menus: 0,
            total: 0,
            slow_count: 0,
            max_frame_ms: 0.0,
        });
        let weight = u64::from(event.count.max(1));
        entry.total += weight;
        match event.via {
            Via::Click => entry.clicks += weight,
            Via::Key => entry.keys += weight,
            Via::Menu => entry.menus += weight,
            _ => {},
        }
        if let Some(frame_ms) = event.frame_ms
            && frame_ms >= SLOW_FRAME_MS
        {
            entry.slow_count += 1;
            if frame_ms > entry.max_frame_ms {
                entry.max_frame_ms = frame_ms;
            }
        }

        // Launch ritual attribution: did this interactive action happen within
        // LAUNCH_RITUAL_WINDOW_MS of the most recent launch?
        if let Some((launch_idx, &launch_at)) = launch_times.iter().enumerate().next_back()
            && !matches!(event.via, Via::Type | Via::Scroll)
            && event.time_ms >= launch_at
            && event.time_ms.saturating_sub(launch_at) <= LAUNCH_RITUAL_WINDOW_MS
        {
            launch_actions
                .entry(key.clone())
                .or_default()
                .insert(launch_idx);
        }

        // Repeat burst detection (ignoring coalesced typing/scroll).
        if matches!(event.via, Via::Click | Via::Key | Via::Menu) {
            let times = recent_same.entry(key.clone()).or_default();
            times.retain(|t| event.time_ms.saturating_sub(*t) <= REPEAT_WINDOW_MS);
            times.push(event.time_ms);
            if times.len() == REPEAT_THRESHOLD {
                *repeat_bursts.entry(key.clone()).or_insert(0) += 1;
            }
        }

        // 2-gram sequence mining for discrete interactive actions.
        if matches!(event.via, Via::Click | Via::Key | Via::Menu | Via::Palette) {
            if let Some((prev_time, prev_mod, prev_msg)) = &prev_user_action {
                let prev_key = (prev_mod.clone(), prev_msg.clone());
                if prev_key != key && event.time_ms.saturating_sub(*prev_time) <= SEQUENCE_WINDOW_MS
                {
                    *bigrams.entry((prev_key, key.clone())).or_insert(0) += 1;
                }
            }
            *action_starts.entry(key.clone()).or_insert(0) += 1;
            prev_user_action = Some((event.time_ms, event.module.clone(), event.msg_name.clone()));
        }
    }

    report.launch_count = launch_times.len();

    // 1. Launch-start rituals.
    if launch_times.len() >= MIN_LAUNCHES {
        let total_launches = launch_times.len() as u64;
        for ((module, msg_name), seen_launches) in &launch_actions {
            let seen = seen_launches.len() as u64;
            let ratio = seen as f64 / total_launches as f64;
            if seen >= MIN_LAUNCHES as u64 && ratio >= LAUNCH_RITUAL_RATIO {
                let since = first_seen
                    .get(&(module.clone(), msg_name.clone()))
                    .map_or_else(|| first_date.clone(), |t| format_date(*t));
                let confidence =
                    (ratio * (1.0 - 1.0 / (total_launches as f64 + 1.5))).clamp(0.4, 0.98);
                report.findings.push(Finding {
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
                    since,
                    confidence: round2(confidence),
                    signal_key: format!("launch:{module}:{msg_name}"),
                    baseline_rate: round2(ratio),
                });
            }
        }
    }

    // 2. Repeat bursts (friction: dead button or slow feedback).
    for ((module, msg_name), bursts) in &repeat_bursts {
        if *bursts >= 2 {
            let since = first_seen
                .get(&(module.clone(), msg_name.clone()))
                .map_or_else(|| first_date.clone(), |t| format_date(*t));
            let confidence = (0.55 + (*bursts as f64 * 0.08)).min(0.95);
            report.findings.push(Finding {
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
                of: actions
                    .get(&(module.clone(), msg_name.clone()))
                    .map_or(*bursts, |a| a.total),
                since,
                confidence: round2(confidence),
                signal_key: format!("repeat:{module}:{msg_name}"),
                baseline_rate: *bursts as f64,
            });
        }
    }

    // 3. Frequent mouse-only actions (shortcut candidates).
    for summary in actions.values() {
        if summary.clicks >= MOUSE_FREQUENT_MIN && summary.keys == 0 {
            let key = (summary.module.clone(), summary.msg_name.clone());
            let since = first_seen
                .get(&key)
                .map_or_else(|| first_date.clone(), |t| format_date(*t));
            let confidence =
                (0.50 + ((summary.clicks - MOUSE_FREQUENT_MIN) as f64 * 0.02)).min(0.92);
            report.findings.push(Finding {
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
                since,
                confidence: round2(confidence),
                signal_key: format!("mouse:{}:{}", summary.module, summary.msg_name),
                baseline_rate: 1.0,
            });
        }
    }

    // 4. Slow actions.
    for summary in actions.values() {
        if summary.slow_count >= SLOW_ACTION_MIN {
            let key = (summary.module.clone(), summary.msg_name.clone());
            let since = first_seen
                .get(&key)
                .map_or_else(|| first_date.clone(), |t| format_date(*t));
            let ratio = summary.slow_count as f64 / summary.total.max(1) as f64;
            let confidence = (0.60 + (ratio * 0.35)).min(0.96);
            report.findings.push(Finding {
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
                since,
                confidence: round2(confidence),
                signal_key: format!("slow:{}:{}", summary.module, summary.msg_name),
                baseline_rate: round2(ratio),
            });
        }
    }

    // 5. Frequent 2-gram sequences.
    for ((first, second), count) in &bigrams {
        let starts = action_starts.get(first).copied().unwrap_or(1).max(1);
        let prob = *count as f64 / starts as f64;
        if *count >= SEQUENCE_MIN_COUNT as u64 && prob >= SEQUENCE_MIN_PROB {
            let since = first_seen
                .get(first)
                .map_or_else(|| first_date.clone(), |t| format_date(*t));
            let confidence = (prob * (1.0 - 1.0 / (*count as f64 + 2.0))).clamp(0.45, 0.95);
            report.findings.push(Finding {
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
                seen: *count,
                of: starts,
                since,
                confidence: round2(confidence),
                signal_key: format!("seq:{}:{}>{}:{}", first.0, first.1, second.0, second.1),
                baseline_rate: round2(prob),
            });
        }
    }

    // 6. Palette misses.
    if palette_misses >= PALETTE_MISS_MIN {
        let confidence = (0.50 + palette_misses as f64 * 0.08).min(0.90);
        report.findings.push(Finding {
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
            since: first_date.clone(),
            confidence: round2(confidence),
            signal_key: "palette:miss".to_owned(),
            baseline_rate: palette_misses as f64,
        });
    }

    // 7. Agent undos summary aggregate.
    if agent_starts > 0 || agent_undos > 0 {
        let payload = serde_json::json!({
            "starts": agent_starts,
            "undos": agent_undos,
        })
        .to_string();
        report.aggregates.push(AggregateRecord {
            key: format!("{app}:acp_outcomes"),
            kind: "acp_outcomes".to_owned(),
            app: app.to_owned(),
            payload,
            updated_at: now_ms,
        });
    }

    // Sort top actions by frequency descending.
    let mut top: Vec<ActionSummary> = actions.into_values().collect();
    top.sort_by(|a, b| {
        b.total
            .cmp(&a.total)
            .then_with(|| a.msg_name.cmp(&b.msg_name))
    });
    top.truncate(30);
    if let Ok(payload) = serde_json::to_string(&top) {
        report.aggregates.push(AggregateRecord {
            key: format!("{app}:top_actions"),
            kind: "top_actions".to_owned(),
            app: app.to_owned(),
            payload,
            updated_at: now_ms,
        });
    }
    report.top_actions = top;

    // Sort findings by confidence descending.
    report.findings.sort_by(|a, b| {
        b.confidence
            .total_cmp(&a.confidence)
            .then_with(|| a.name.cmp(&b.name))
    });
    if let Ok(payload) = serde_json::to_string(&report.findings) {
        report.aggregates.push(AggregateRecord {
            key: format!("{app}:findings"),
            kind: "findings".to_owned(),
            app: app.to_owned(),
            payload,
            updated_at: now_ms,
        });
    }

    report
}

/// Re-measures a specific `signal_key` on events recorded after `since_ms`
/// (section 3.3: "Two weeks later the miners measure again").
///
/// Returns `Some(rate)` when enough post-change activity exists to judge.
pub fn measure_signal(events: &[Event], signal_key: &str, since_ms: i64) -> Option<f64> {
    let after: Vec<&Event> = events.iter().filter(|e| e.time_ms >= since_ms).collect();
    if after.is_empty() {
        return None;
    }
    if let Some(rest) = signal_key.strip_prefix("launch:") {
        let (module, msg_name) = rest.split_once(':')?;
        let launches: Vec<i64> = after
            .iter()
            .filter(|e| e.via == Via::Window && e.msg_name == "window:launch")
            .map(|e| e.time_ms)
            .collect();
        if launches.len() < MIN_LAUNCHES {
            return None;
        }
        let mut seen = BTreeSet::new();
        for event in &after {
            if event.module == module
                && event.msg_name == msg_name
                && let Some((idx, &launch_at)) = launches
                    .iter()
                    .enumerate()
                    .rfind(|(_, t)| **t <= event.time_ms)
                && event.time_ms.saturating_sub(launch_at) <= LAUNCH_RITUAL_WINDOW_MS
            {
                seen.insert(idx);
            }
        }
        return Some(round2(seen.len() as f64 / launches.len() as f64));
    }
    if let Some(rest) = signal_key.strip_prefix("mouse:") {
        let (module, msg_name) = rest.split_once(':')?;
        let mut clicks = 0u64;
        let mut total = 0u64;
        for event in &after {
            if event.module == module && event.msg_name == msg_name {
                let w = u64::from(event.count.max(1));
                total += w;
                if event.via == Via::Click {
                    clicks += w;
                }
            }
        }
        if total < 3 {
            return None;
        }
        return Some(round2(clicks as f64 / total as f64));
    }
    if let Some(rest) = signal_key.strip_prefix("slow:") {
        let (module, msg_name) = rest.split_once(':')?;
        let mut slow = 0u64;
        let mut total = 0u64;
        for event in &after {
            if event.module == module && event.msg_name == msg_name {
                total += u64::from(event.count.max(1));
                if event.frame_ms.is_some_and(|ms| ms >= SLOW_FRAME_MS) {
                    slow += 1;
                }
            }
        }
        if total < 3 {
            return None;
        }
        return Some(round2(slow as f64 / total as f64));
    }
    if let Some(rest) = signal_key.strip_prefix("repeat:") {
        let (module, msg_name) = rest.split_once(':')?;
        let mut bursts = 0u64;
        let mut window: Vec<i64> = Vec::new();
        for event in &after {
            if event.module == module
                && event.msg_name == msg_name
                && matches!(event.via, Via::Click | Via::Key | Via::Menu)
            {
                window.retain(|t| event.time_ms.saturating_sub(*t) <= REPEAT_WINDOW_MS);
                window.push(event.time_ms);
                if window.len() == REPEAT_THRESHOLD {
                    bursts += 1;
                }
            }
        }
        return Some(bursts as f64);
    }
    if let Some(rest) = signal_key.strip_prefix("seq:") {
        let (first_part, second_part) = rest.split_once('>')?;
        let (first_mod, first_msg) = first_part.split_once(':')?;
        let (second_mod, second_msg) = second_part.split_once(':')?;
        let mut starts = 0u64;
        let mut pairs = 0u64;
        let mut prev_user_action: Option<(i64, &str, &str)> = None;
        for event in &after {
            if event.via == Via::Window && event.msg_name == "window:launch" {
                prev_user_action = None;
                continue;
            }
            if !matches!(event.via, Via::Click | Via::Key | Via::Menu | Via::Palette) {
                continue;
            }
            if let Some((prev_time, prev_mod, prev_msg)) = prev_user_action
                && prev_mod == first_mod
                && prev_msg == first_msg
                && (event.module != first_mod || event.msg_name != first_msg)
                && event.module == second_mod
                && event.msg_name == second_msg
                && event.time_ms.saturating_sub(prev_time) <= SEQUENCE_WINDOW_MS
            {
                pairs += 1;
            }
            if event.module == first_mod && event.msg_name == first_msg {
                starts += 1;
            }
            prev_user_action = Some((
                event.time_ms,
                event.module.as_str(),
                event.msg_name.as_str(),
            ));
        }
        if starts < 3 {
            return None;
        }
        return Some(round2(pairs as f64 / starts as f64));
    }
    if signal_key == "palette:miss" {
        let mut misses = 0u64;
        let mut typed_at: Option<i64> = None;
        for event in &after {
            if is_palette_event(event) {
                if event.via == Via::Type {
                    typed_at = Some(event.time_ms);
                } else if matches!(
                    event.msg_name.as_str(),
                    "escape" | "dismiss" | "close" | "cancel"
                ) && let Some(t) = typed_at.take()
                    && event.time_ms.saturating_sub(t) <= 15_000
                {
                    misses += 1;
                } else {
                    typed_at = None;
                }
            }
        }
        return Some(misses as f64);
    }
    None
}

fn is_palette_event(event: &Event) -> bool {
    event.module.contains("palette")
        || event
            .instance
            .as_deref()
            .is_some_and(|i| i.contains("palette"))
        || event.via == Via::Palette
}

/// Milliseconds covering the default mining lookback window (30 days).
pub const MINE_WINDOW_MS: i64 = 30 * DAY_MS;

/// Formats a UTC millisecond timestamp as `YYYY-MM-DD`.
pub fn format_date(time_ms: i64) -> String {
    let secs = time_ms.div_euclid(1_000);
    DateTime::<Utc>::from_timestamp(secs, 0).map_or_else(
        || "1970-01-01".to_owned(),
        |dt| dt.format("%Y-%m-%d").to_string(),
    )
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Turns arbitrary module/message names into a safe lowercase filename slug.
pub fn slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    let mut last_dash = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 64 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "pattern".to_owned()
    } else {
        out
    }
}
