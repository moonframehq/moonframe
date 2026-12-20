//! 5-second background hang watchdog for Moonmail's provider/UI loop.
//!
//! Design goals:
//! - Beat every 1 second while the loop is active; trigger after 5 seconds of no
//!   progress.
//! - Catch stalls inside any `enter(phase)` work guard even when periodic ticks
//!   are disabled.
//! - Zero idle wakeups, zero idle timers, zero UI redraws: when disarmed and no
//!   work guard is active, the `moonmail-hang-watch` thread parks in
//!   `Condvar::wait` with no timeout.
//! - Zero file I/O on the provider/UI thread: all `hang-*.txt` writes and
//!   recovery updates run exclusively on the watchdog background thread.

use {
    super::{Profile, file_timestamp, prune_reports, redact::Redactor},
    std::{
        fmt::Write as _,
        fs::{self, OpenOptions},
        io::{self, Write as _},
        path::{Path, PathBuf},
        sync::{
            Arc, Condvar, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        thread::{self, JoinHandle},
        time::{Duration, Instant},
    },
};

/// Target beat cadence from the active provider/UI loop.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
/// Default stall threshold before writing a hang report.
pub const DEFAULT_HANG_THRESHOLD: Duration = Duration::from_secs(5);
/// Maximum `hang-*.txt` reports retained on disk.
pub const MAX_HANG_REPORTS: usize = 5;

const HANG_PREFIX: &str = "hang-";
const HANG_SUFFIX: &str = ".txt";

/// Configuration for [`HangWatchdog`].
#[derive(Clone, Debug)]
pub struct WatchdogConfig {
    pub logs_dir: PathBuf,
    pub threshold: Duration,
    pub max_reports: usize,
    pub version: String,
    pub profile: Profile,
    pub redactor: Redactor,
}

impl WatchdogConfig {
    pub fn new(logs_dir: PathBuf, profile: Profile) -> Self {
        Self {
            logs_dir,
            threshold: DEFAULT_HANG_THRESHOLD,
            max_reports: MAX_HANG_REPORTS,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            profile,
            redactor: Redactor::new(),
        }
    }
}

struct ActiveHang {
    started_at: Instant,
    report_path: PathBuf,
}

struct PendingRecovery {
    report_path: PathBuf,
    duration: Duration,
    phase: String,
}

struct WatchState {
    stopped: bool,
    heartbeat_armed: bool,
    in_flight: usize,
    beat_seq: u64,
    last_beat: Instant,
    phase: String,
    active_hang: Option<ActiveHang>,
    pending_recoveries: Vec<PendingRecovery>,
}

struct Shared {
    state: Mutex<WatchState>,
    wake: Condvar,
}

/// Owns the `moonmail-hang-watch` background thread and stops it cleanly on drop.
pub struct HangWatchdog {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// Cloneable handle passed to the provider/UI loop for zero-I/O beats and work guards.
#[derive(Clone)]
pub struct WatchdogHandle {
    shared: Arc<Shared>,
}

/// RAII guard marking an active provider/UI step (`start`, `receive`, `tick`).
pub struct WorkGuard {
    shared: Arc<Shared>,
}

impl HangWatchdog {
    /// Start the `moonmail-hang-watch` background thread. It starts parked
    /// (zero idle wakeups) until the first [`WatchdogHandle::beat`] or
    /// [`WatchdogHandle::enter`].
    pub fn start(config: WatchdogConfig) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(WatchState {
                stopped: false,
                heartbeat_armed: false,
                in_flight: 0,
                beat_seq: 0,
                last_beat: Instant::now(),
                phase: "startup".to_owned(),
                active_hang: None,
                pending_recoveries: Vec::new(),
            }),
            wake: Condvar::new(),
        });
        let worker_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("moonmail-hang-watch".to_owned())
            .spawn(move || watch_loop(worker_shared, config))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Return a lightweight handle for the provider/UI loop.
    pub fn handle(&self) -> WatchdogHandle {
        WatchdogHandle {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Stop and join the watchdog thread explicitly.
    pub fn stop(&mut self) {
        {
            let mut state = lock_state(&self.shared);
            state.stopped = true;
            self.shared.wake.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for HangWatchdog {
    fn drop(&mut self) {
        self.stop();
    }
}

impl WatchdogHandle {
    /// Record a periodic heartbeat beat from an active loop (called at most
    /// once per [`HEARTBEAT_INTERVAL`]). Arms periodic hang monitoring until
    /// [`Self::set_idle`] is called.
    pub fn beat(&self, phase: &str) {
        let mut state = lock_state(&self.shared);
        let was_idle = !state.heartbeat_armed && state.in_flight == 0;
        state.heartbeat_armed = true;
        state.beat_seq = state.beat_seq.wrapping_add(1);
        state.last_beat = Instant::now();
        if !phase.is_empty() {
            state.phase.clear();
            state.phase.push_str(phase);
        }
        let recovered = complete_hang_locked(&mut state);
        if was_idle || recovered {
            self.shared.wake.notify_one();
        }
    }

    /// Disarm periodic heartbeat monitoring so the watchdog thread parks with
    /// zero wakeups while the app is completely idle.
    pub fn set_idle(&self) {
        let mut state = lock_state(&self.shared);
        let recovered = complete_hang_locked(&mut state);
        if state.heartbeat_armed || recovered {
            state.heartbeat_armed = false;
            self.shared.wake.notify_one();
        }
    }

    /// Enter a monitored work span (e.g. `start`, `action:move`, `tick`).
    /// Arms monitoring while the returned [`WorkGuard`] is live, even if the
    /// periodic heartbeat is disarmed for idle zero-wakeup mode.
    pub fn enter(&self, phase: &str) -> WorkGuard {
        {
            let mut state = lock_state(&self.shared);
            let was_idle = !state.heartbeat_armed && state.in_flight == 0;
            state.in_flight = state.in_flight.saturating_add(1);
            state.beat_seq = state.beat_seq.wrapping_add(1);
            state.last_beat = Instant::now();
            state.phase.clear();
            state.phase.push_str(phase);
            let recovered = complete_hang_locked(&mut state);
            if was_idle || recovered {
                self.shared.wake.notify_one();
            }
        }
        WorkGuard {
            shared: Arc::clone(&self.shared),
        }
    }

    #[cfg(test)]
    pub(crate) fn is_monitoring(&self) -> bool {
        let state = lock_state(&self.shared);
        state.heartbeat_armed || state.in_flight > 0
    }
}

impl Drop for WorkGuard {
    fn drop(&mut self) {
        let mut state = lock_state(&self.shared);
        state.in_flight = state.in_flight.saturating_sub(1);
        state.beat_seq = state.beat_seq.wrapping_add(1);
        state.last_beat = Instant::now();
        let recovered = complete_hang_locked(&mut state);
        let now_idle = !state.heartbeat_armed && state.in_flight == 0;
        if recovered || now_idle {
            self.shared.wake.notify_one();
        }
    }
}

fn complete_hang_locked(state: &mut WatchState) -> bool {
    let Some(hang) = state.active_hang.take() else {
        return false;
    };
    let duration = hang.started_at.elapsed();
    state.pending_recoveries.push(PendingRecovery {
        report_path: hang.report_path,
        duration,
        phase: state.phase.clone(),
    });
    true
}

fn lock_state(shared: &Shared) -> std::sync::MutexGuard<'_, WatchState> {
    shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn watch_loop(shared: Arc<Shared>, config: WatchdogConfig) {
    loop {
        let (recoveries, trigger) = {
            let mut state = lock_state(&shared);
            loop {
                if !state.pending_recoveries.is_empty() {
                    let pending = std::mem::take(&mut state.pending_recoveries);
                    break (pending, None);
                }
                if state.stopped {
                    return;
                }
                let active = state.heartbeat_armed || state.in_flight > 0;
                if !active || state.active_hang.is_some() {
                    // Zero-wakeup park when completely idle or awaiting recovery.
                    state = shared
                        .wake
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    continue;
                }
                let elapsed = state.last_beat.elapsed();
                if elapsed >= config.threshold {
                    let snapshot = (
                        state.beat_seq,
                        state.last_beat,
                        elapsed,
                        state.phase.clone(),
                    );
                    break (Vec::new(), Some(snapshot));
                }
                let remaining = config.threshold.saturating_sub(elapsed);
                let (next_state, _) = shared
                    .wake
                    .wait_timeout(state, remaining)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = next_state;
            }
        };

        for recovery in recoveries {
            record_recovery(&config, &recovery);
        }

        if let Some((seq, started_at, stalled_for, phase)) = trigger {
            let redacted_phase = config.redactor.redact_line(&phase);
            let body = format_hang_report(&config, &phase, stalled_for);
            let report_path = write_hang_report(&config.logs_dir, &body, config.max_reports).ok();
            tracing::error!(
                target: "moonmail::diagnostics",
                phase = %redacted_phase,
                stalled_ms = stalled_for.as_millis() as u64,
                report = %report_path
                    .as_ref()
                    .map(|p| config.redactor.redact_line(&p.display().to_string()))
                    .unwrap_or_else(|| "write-failed".to_owned()),
                "provider/UI loop hang detected"
            );

            if let Some(path) = report_path {
                let mut state = lock_state(&shared);
                if state.beat_seq == seq && (state.heartbeat_armed || state.in_flight > 0) {
                    state.active_hang = Some(ActiveHang {
                        started_at,
                        report_path: path,
                    });
                } else {
                    // The loop already unblocked while we were writing the hang report.
                    let recovered_phase = state.phase.clone();
                    state.pending_recoveries.push(PendingRecovery {
                        report_path: path,
                        duration: started_at.elapsed(),
                        phase: recovered_phase,
                    });
                }
            }
        }
    }
}

fn record_recovery(config: &WatchdogConfig, recovery: &PendingRecovery) {
    let secs = recovery.duration.as_secs_f64();
    let redacted_phase = config.redactor.redact_line(&recovery.phase);
    let line = format!(
        "\nrecovered_at: {}\nrecovered_after_secs: {:.3}\n",
        chrono::Utc::now().to_rfc3339(),
        secs
    );
    if let Ok(mut file) = OpenOptions::new().append(true).open(&recovery.report_path) {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
    tracing::warn!(
        target: "moonmail::diagnostics",
        phase = %redacted_phase,
        recovered_secs = format_args!("{secs:.3}"),
        report = %config
            .redactor
            .redact_line(&recovery.report_path.display().to_string()),
        "provider/UI loop recovered from hang"
    );
}

fn format_hang_report(config: &WatchdogConfig, phase: &str, stalled_for: Duration) -> String {
    let mut raw = String::with_capacity(512);
    let _ = writeln!(raw, "Moonmail Hang Report");
    let _ = writeln!(raw, "timestamp: {}", chrono::Utc::now().to_rfc3339());
    let _ = writeln!(raw, "version: {}", config.version);
    let _ = writeln!(raw, "profile: {}", config.profile.as_str());
    let _ = writeln!(raw, "os: {}", std::env::consts::OS);
    let _ = writeln!(raw, "arch: {}", std::env::consts::ARCH);
    let _ = writeln!(raw, "pid: {}", std::process::id());
    let _ = writeln!(raw, "threshold_secs: {:.3}", config.threshold.as_secs_f64());
    let _ = writeln!(raw, "stalled_secs: {:.3}", stalled_for.as_secs_f64());
    let _ = writeln!(raw, "last_phase: {phase}");
    let threads = collect_thread_snapshot();
    if !threads.is_empty() {
        let _ = writeln!(raw);
        let _ = writeln!(raw, "threads:");
        let _ = write!(raw, "{threads}");
    }
    config.redactor.redact_text(&raw)
}

/// Safe, zero-unsafe thread inspection on Linux via `/proc/self/task`.
#[cfg(target_os = "linux")]
fn collect_thread_snapshot() -> String {
    let Ok(entries) = fs::read_dir("/proc/self/task") else {
        return String::new();
    };
    let mut lines = Vec::new();
    for entry in entries.flatten() {
        let tid = entry.file_name().to_string_lossy().into_owned();
        let dir = entry.path();
        let name = fs::read_to_string(dir.join("comm"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|_| "unknown".to_owned());
        let wchan = fs::read_to_string(dir.join("wchan"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|_| "-".to_owned());
        let state = fs::read_to_string(dir.join("status"))
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("State:"))
                    .map(|l| l.trim_start_matches("State:").trim().to_owned())
            })
            .unwrap_or_else(|| "?".to_owned());
        lines.push(format!(
            "  tid={tid} name={name} state={state} wchan={wchan}\n"
        ));
    }
    lines.sort();
    lines.concat()
}

#[cfg(not(target_os = "linux"))]
fn collect_thread_snapshot() -> String {
    String::new()
}

/// List existing hang reports in `logs_dir`, oldest first.
pub fn latest_hang_reports(logs_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return Vec::new();
    };
    let mut reports: Vec<(std::time::SystemTime, String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !(name.starts_with(HANG_PREFIX) && name.ends_with(HANG_SUFFIX)) {
                return None;
            }
            let modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, name, entry.path()))
        })
        .collect();
    reports.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    reports.into_iter().map(|(_, _, p)| p).collect()
}

fn write_hang_report(logs_dir: &Path, body: &str, keep: usize) -> io::Result<PathBuf> {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    fs::create_dir_all(logs_dir)?;
    let stamp = file_timestamp();
    let pid = std::process::id();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let candidate = logs_dir.join(format!("{HANG_PREFIX}{stamp}-{pid}{HANG_SUFFIX}"));
    let path = if !candidate.exists() {
        candidate
    } else {
        logs_dir.join(format!("{HANG_PREFIX}{stamp}-{pid}-{seq}{HANG_SUFFIX}"))
    };
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    file.write_all(body.as_bytes())?;
    file.flush()?;
    prune_reports(logs_dir, HANG_PREFIX, HANG_SUFFIX, keep);
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(dir: &Path, threshold: Duration) -> WatchdogConfig {
        WatchdogConfig {
            logs_dir: dir.to_owned(),
            threshold,
            max_reports: MAX_HANG_REPORTS,
            version: "0.1.0-test".to_owned(),
            profile: Profile::Demo,
            redactor: Redactor::with_home("/Users/alice"),
        }
    }

    #[test]
    fn triggers_hang_report_redacts_phase_and_records_recovery_duration() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut watchdog = HangWatchdog::start(test_config(dir.path(), Duration::from_millis(80)))?;
        let handle = watchdog.handle();

        // Enter a simulated stalled work guard containing PII to verify redaction.
        let guard = handle.enter("action:sync alice@example.com /Users/alice/mail");
        let deadline = Instant::now() + Duration::from_secs(2);
        while latest_hang_reports(dir.path()).is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(15));
        }
        let reports = latest_hang_reports(dir.path());
        assert_eq!(reports.len(), 1, "expected one hang report");

        let before_recovery = fs::read_to_string(&reports[0])?;
        assert!(
            before_recovery.contains("Moonmail Hang Report"),
            "{before_recovery}"
        );
        assert!(
            before_recovery.contains("[REDACTED_EMAIL]"),
            "{before_recovery}"
        );
        assert!(before_recovery.contains("~/mail"), "{before_recovery}");
        assert!(
            !before_recovery.contains("alice@example.com"),
            "{before_recovery}"
        );
        assert!(
            !before_recovery.contains("/Users/alice"),
            "{before_recovery}"
        );

        // Drop the stalled guard and verify recovery duration is appended.
        drop(guard);
        let recover_deadline = Instant::now() + Duration::from_secs(2);
        let mut after_recovery = String::new();
        while Instant::now() < recover_deadline {
            after_recovery = fs::read_to_string(&reports[0])?;
            if after_recovery.contains("recovered_after_secs:") {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        assert!(
            after_recovery.contains("recovered_after_secs:"),
            "expected recovery line in `{after_recovery}`"
        );

        watchdog.stop();
        Ok(())
    }

    #[test]
    fn idle_mode_parks_without_false_hangs() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut watchdog = HangWatchdog::start(test_config(dir.path(), Duration::from_millis(60)))?;
        let handle = watchdog.handle();

        // Starts idle (zero wakeups) and stays quiet past the threshold.
        assert!(!handle.is_monitoring());
        thread::sleep(Duration::from_millis(150));
        assert!(latest_hang_reports(dir.path()).is_empty());

        // Arm via beat, then immediately park idle before threshold expires.
        handle.beat("tick");
        assert!(handle.is_monitoring());
        handle.set_idle();
        assert!(!handle.is_monitoring());
        thread::sleep(Duration::from_millis(150));
        assert!(latest_hang_reports(dir.path()).is_empty());

        watchdog.stop();
        Ok(())
    }

    #[test]
    fn retains_only_newest_five_hang_reports() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        for i in 0..8 {
            fs::write(
                dir.path().join(format!("hang-20261219-00000{i}Z-99.txt")),
                format!("hang {i}"),
            )?;
        }
        let newest = write_hang_report(dir.path(), "newest hang", MAX_HANG_REPORTS)?;
        let remaining = latest_hang_reports(dir.path());
        assert_eq!(remaining.len(), MAX_HANG_REPORTS);
        assert!(remaining.contains(&newest));
        Ok(())
    }
}
