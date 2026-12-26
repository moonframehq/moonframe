//! Deterministic, model-free Rust miners over raw activity events.
//!
//! Miners run off the main thread when the user is idle (after 60 s without
//! input, at most hourly) or on demand from the devtools Activity tab. They
//! turn raw events into durable aggregates (kept beyond the 30-day raw
//! retention window) and structured candidate [`Finding`]s for memory files.

use {
    crate::{Event, writer::DAY_MS},
    chrono::{DateTime, Utc},
    serde::{Deserialize, Serialize},
};

// keep-sorted start
mod findings;
mod measure;
mod tally;
// keep-sorted end

pub use measure::measure_signal;
use tally::Tally;

/// Slow frame threshold in milliseconds (matches `moonframe_core::perf::SLOW`).
pub const SLOW_FRAME_MS: f32 = 8.0;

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
    let Some(tally) = Tally::of(events) else {
        return report;
    };
    report.launch_count = tally.launches();
    report.findings = findings::all(&tally, app);

    let aggregate = |kind: &str, payload: String| AggregateRecord {
        key: format!("{app}:{kind}"),
        kind: kind.to_owned(),
        app: app.to_owned(),
        payload,
        updated_at: now_ms,
    };
    if tally.agent_starts > 0 || tally.agent_undos > 0 {
        let payload = serde_json::json!({
            "starts": tally.agent_starts,
            "undos": tally.agent_undos,
        });
        report
            .aggregates
            .push(aggregate("acp_outcomes", payload.to_string()));
    }
    report.top_actions = tally.top_actions();
    if let Ok(payload) = serde_json::to_string(&report.top_actions) {
        report.aggregates.push(aggregate("top_actions", payload));
    }
    if let Ok(payload) = serde_json::to_string(&report.findings) {
        report.aggregates.push(aggregate("findings", payload));
    }
    report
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
