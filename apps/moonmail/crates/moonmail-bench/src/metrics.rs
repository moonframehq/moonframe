//! Latency summaries, memory sampling, and JSON report schema for `moonmail-bench`.

use {
    serde::{Deserialize, Serialize},
    std::time::Duration,
};

/// Current JSON report schema version for `moonmail-bench run`.
pub const REPORT_SCHEMA_VERSION: u32 = 1;

/// Summary statistics for a single latency metric (milliseconds).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct LatencyStats {
    pub n: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub mean_ms: f64,
}

impl LatencyStats {
    /// Summarize raw [`Duration`] samples into rounded millisecond percentiles.
    pub fn from_durations(samples: &[Duration]) -> Self {
        let mut ms: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
        Self::from_millis(&mut ms)
    }

    /// Summarize raw millisecond values (sorts in place).
    pub fn from_millis(values: &mut [f64]) -> Self {
        if values.is_empty() {
            return Self::default();
        }
        values.sort_by(f64::total_cmp);
        let mean = values.iter().sum::<f64>() / (values.len() as f64);
        let max = values.last().copied().unwrap_or(0.0);
        Self {
            n: values.len(),
            p50_ms: round3(percentile(values, 50.0)),
            p95_ms: round3(percentile(values, 95.0)),
            p99_ms: round3(percentile(values, 99.0)),
            max_ms: round3(max),
            mean_ms: round3(mean),
        }
    }
}

/// Process RSS/memory footprint checkpoints in MiB.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct MemorySnapshot {
    pub start_mb: f64,
    pub peak_mb: f64,
    pub rest_mb: f64,
}

/// Core interactive latency metrics recorded by `moonmail-bench run`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct BenchMetrics {
    pub click_select_ms: LatencyStats,
    pub click_select_plain_ms: LatencyStats,
    pub click_select_html_ms: LatencyStats,
    pub click_select_large_ms: LatencyStats,
    pub list_page_ms: LatencyStats,
    pub search_ms: LatencyStats,
    pub folder_switch_ms: LatencyStats,
}

/// Complete JSON report written by `moonmail-bench run` and compared by
/// `scripts/bench_compare.py`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BenchReport {
    pub schema_version: u32,
    pub label: String,
    pub timestamp: String,
    pub os: String,
    pub arch: String,
    pub messages: usize,
    pub memory_mb: MemorySnapshot,
    pub metrics: BenchMetrics,
}

fn percentile(sorted: &[f64], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let k = ((sorted.len() - 1) as f64) * (pct / 100.0);
    let lo = k.floor() as usize;
    let hi = k.ceil() as usize;
    let lo_v = sorted.get(lo).copied().unwrap_or(0.0);
    let hi_v = sorted.get(hi).copied().unwrap_or(lo_v);
    if lo == hi {
        lo_v
    } else {
        lo_v * ((hi as f64) - k) + hi_v * (k - (lo as f64))
    }
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Sample the current process's resident memory (MiB) without `unsafe`.
///
/// Uses `/proc/self/smaps_rollup` (`Pss:`/`Rss:`) or `/proc/self/status`
/// (`VmRSS:`) on Linux, and `ps -o rss= -p <pid>` on macOS/Unix.
pub fn sample_rss_mb() -> Option<f64> {
    #[cfg(target_os = "linux")]
    {
        if let Some(mb) = parse_proc_kb_file("/proc/self/smaps_rollup", &["Pss:", "Rss:"]) {
            return Some(round3(mb));
        }
        if let Some(mb) = parse_proc_kb_file("/proc/self/status", &["VmRSS:"]) {
            return Some(round3(mb));
        }
    }
    #[cfg(unix)]
    {
        let pid = std::process::id().to_string();
        let output = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let kib = text.trim().parse::<f64>().ok()?;
        Some(round3(kib / 1024.0))
    }
    #[cfg(not(unix))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
fn parse_proc_kb_file(path: &str, keys: &[&str]) -> Option<f64> {
    let text = std::fs::read_to_string(path).ok()?;
    for key in keys {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix(key)
                && let Some(num) = rest.split_whitespace().next()
                && let Ok(kib) = num.parse::<f64>()
            {
                return Some(kib / 1024.0);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latency_stats_computes_exact_percentiles() {
        let mut values = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let stats = LatencyStats::from_millis(&mut values);
        assert_eq!(stats.n, 5);
        assert_eq!(stats.p50_ms, 30.0);
        assert_eq!(stats.p95_ms, 48.0);
        assert_eq!(stats.max_ms, 50.0);
        assert_eq!(stats.mean_ms, 30.0);
    }

    #[test]
    fn sample_rss_returns_positive_memory_on_unix() {
        #[cfg(unix)]
        {
            let rss = sample_rss_mb();
            assert!(rss.is_some_and(|mb| mb > 0.1), "rss={rss:?}");
        }
    }
}
