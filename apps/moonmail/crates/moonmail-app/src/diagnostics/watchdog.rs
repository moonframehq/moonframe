//! 5-second background hang watchdog for Moonmail's provider/UI loop.
//!
//! Design goals:
//! - Lock-free hot path: `enter()`, `WorkGuard::drop()`, and active `beat()`
//!   update atomics with zero mutex acquisitions and zero heap allocations
//!   while already active.
//! - Beat every 1 second while the loop is active; trigger after 5 seconds of
//!   no progress.
//! - Zero idle wakeups, zero idle timers, zero UI redraws: when `set_idle()`
//!   disarms monitoring and no `WorkGuard` is live, the `moonmail-hang-watch`
//!   thread parks in `Condvar::wait` with no timeout.
//! - Failed report writes still mark the hang active so an unwritable log
//!   directory never triggers nonstop retries or CPU spin.
//! - Zero file I/O on the provider/UI thread: all `hang-*.txt` writes and
//!   recovery updates run exclusively on the watchdog background thread.

use {
    super::{Profile, file_timestamp, prune_reports, redact::Redactor, write_private_file},
    std::{
        fmt::Write as _,
        fs::{self, OpenOptions},
        io::{self, Write as _},
        path::{Path, PathBuf},
        sync::{
            Arc, Condvar, Mutex,
            atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering},
        },
        thread::{self, JoinHandle},
        time::{Duration, Instant},
    },
};

/// Target beat cadence from the active provider/UI loop.
pub(crate) const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
/// Default stall threshold before writing a hang report.
const DEFAULT_HANG_THRESHOLD: Duration = Duration::from_secs(5);
/// Maximum `hang-*.txt` reports retained on disk.
const MAX_HANG_REPORTS: usize = 5;

const HANG_PREFIX: &str = "hang-";
const HANG_SUFFIX: &str = ".txt";

const PHASE_STARTUP: u8 = 0;
const PHASE_START: u8 = 1;
const PHASE_TICK: u8 = 2;
const PHASE_ACTION: u8 = 3;
const PHASE_CUSTOM: u8 = 4;

/// Configuration for [`HangWatchdog`].
#[derive(Clone, Debug)]
pub(crate) struct WatchdogConfig {
    logs_dir: PathBuf,
    threshold: Duration,
    max_reports: usize,
    version: String,
    profile: Profile,
    redactor: Redactor,
}

impl WatchdogConfig {
    pub(crate) fn new(logs_dir: PathBuf, profile: Profile) -> Self {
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
    /// `None` if writing `hang-*.txt` failed (e.g. disk full); still recorded so
    /// the watchdog does not spin retrying on every tick of the same stall.
    report_path: Option<PathBuf>,
}

struct PendingRecovery {
    report_path: Option<PathBuf>,
    duration: Duration,
    phase: String,
}

struct WatchState {
    stopped: bool,
    custom_phase: String,
    active_hang: Option<ActiveHang>,
    pending_recoveries: Vec<PendingRecovery>,
}

struct Shared {
    epoch: Instant,
    /// Monotonic milliseconds since `epoch` of the latest beat/work transition.
    last_beat_ms: AtomicU64,
    /// Monotonic counter bumped on every beat/enter/drop for race-free checks.
    beat_seq: AtomicU64,
    /// Whether periodic heartbeat monitoring is currently armed.
    heartbeat_armed: AtomicBool,
    /// Number of active [`WorkGuard`] instances.
    in_flight: AtomicUsize,
    /// Set while a hang has been reported and recovery has not yet occurred.
    hang_active: AtomicBool,
    /// Fast-path phase tag avoiding mutex locks on `start`/`tick`/`action`.
    phase_tag: AtomicU8,
    /// Counts watchdog loop wakeups (verified in idle zero-wakeup tests).
    #[cfg(test)]
    wakeups: AtomicU64,
    state: Mutex<WatchState>,
    wake: Condvar,
}

impl Shared {
    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }

    fn is_active(&self) -> bool {
        self.heartbeat_armed.load(Ordering::Acquire) || self.in_flight.load(Ordering::Acquire) > 0
    }

    fn touch_lock_free(&self) {
        self.last_beat_ms.store(self.now_ms(), Ordering::Release);
        // `SeqCst` pairs with `hang_active.store(true, SeqCst)` +
        // `beat_seq.load(SeqCst)` in `watch_loop` so a concurrent beat during
        // hang publication can never miss recovery.
        self.beat_seq.fetch_add(1, Ordering::SeqCst);
    }

    fn current_phase(&self, state: &WatchState) -> String {
        match self.phase_tag.load(Ordering::Acquire) {
            PHASE_START => "start".to_owned(),
            PHASE_TICK => "tick".to_owned(),
            PHASE_ACTION => {
                if state.custom_phase.is_empty() {
                    "action".to_owned()
                } else {
                    state.custom_phase.clone()
                }
            },
            PHASE_CUSTOM => state.custom_phase.clone(),
            _ => "startup".to_owned(),
        }
    }

    fn notify_recovery_if_hung(&self) {
        if !self.hang_active.load(Ordering::SeqCst) {
            return;
        }
        let mut state = lock_state(self);
        if let Some(hang) = state.active_hang.take() {
            self.hang_active.store(false, Ordering::SeqCst);
            let phase = self.current_phase(&state);
            state.pending_recoveries.push(PendingRecovery {
                report_path: hang.report_path,
                duration: hang.started_at.elapsed(),
                phase,
            });
            self.wake.notify_one();
        }
    }
}

/// Owns the `moonmail-hang-watch` background thread and stops it cleanly on drop.
pub(crate) struct HangWatchdog {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// Cloneable handle passed to the provider/UI loop for lock-free beats and work guards.
#[derive(Clone)]
pub(crate) struct WatchdogHandle {
    shared: Arc<Shared>,
}

/// RAII guard marking an active provider/UI step (`start`, `receive`, `tick`).
pub(crate) struct WorkGuard {
    shared: Arc<Shared>,
}

impl HangWatchdog {
    /// Start the `moonmail-hang-watch` background thread. It starts parked
    /// (zero idle wakeups) until the first [`WatchdogHandle::beat`] or
    /// [`WatchdogHandle::enter`].
    pub(crate) fn start(config: WatchdogConfig) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            epoch: Instant::now(),
            last_beat_ms: AtomicU64::new(0),
            beat_seq: AtomicU64::new(0),
            heartbeat_armed: AtomicBool::new(false),
            in_flight: AtomicUsize::new(0),
            hang_active: AtomicBool::new(false),
            phase_tag: AtomicU8::new(PHASE_STARTUP),
            #[cfg(test)]
            wakeups: AtomicU64::new(0),
            state: Mutex::new(WatchState {
                stopped: false,
                custom_phase: String::new(),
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
    pub(crate) fn handle(&self) -> WatchdogHandle {
        WatchdogHandle {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Stop and join the watchdog thread explicitly.
    fn stop(&mut self) {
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
    /// once per [`HEARTBEAT_INTERVAL`]). Lock-free when already armed.
    pub(crate) fn beat(&self) {
        self.shared.touch_lock_free();
        self.shared.phase_tag.store(PHASE_TICK, Ordering::Release);
        let was_armed = self.shared.heartbeat_armed.swap(true, Ordering::AcqRel);
        self.shared.notify_recovery_if_hung();
        if !was_armed && self.shared.in_flight.load(Ordering::Acquire) == 0 {
            let _guard = lock_state(&self.shared);
            self.shared.wake.notify_one();
        }
    }

    /// Disarm periodic heartbeat monitoring so the watchdog thread parks with
    /// zero wakeups while the app is completely idle.
    pub(crate) fn set_idle(&self) {
        self.shared.notify_recovery_if_hung();
        if self.shared.heartbeat_armed.swap(false, Ordering::AcqRel) {
            let _guard = lock_state(&self.shared);
            self.shared.wake.notify_one();
        }
    }

    /// Enter a lock-free monitored span for `start()`.
    pub(crate) fn enter_start(&self) -> WorkGuard {
        self.enter_tagged(PHASE_START)
    }

    /// Enter a lock-free monitored span for `tick()`.
    pub(crate) fn enter_tick(&self) -> WorkGuard {
        self.enter_tagged(PHASE_TICK)
    }

    /// Enter a lock-free monitored span for a provider `receive()` action.
    pub(crate) fn enter_action(&self) -> WorkGuard {
        self.enter_tagged(PHASE_ACTION)
    }

    /// Enter a monitored span with a custom diagnostic phase string (used when
    /// attaching contextual detail in tests or non-hot paths).
    #[cfg(test)]
    pub(crate) fn enter_named(&self, phase: &str) -> WorkGuard {
        {
            let mut state = lock_state(&self.shared);
            state.custom_phase.clear();
            state.custom_phase.push_str(phase);
        }
        self.enter_tagged(PHASE_CUSTOM)
    }

    fn enter_tagged(&self, tag: u8) -> WorkGuard {
        self.shared.phase_tag.store(tag, Ordering::Release);
        self.shared.touch_lock_free();
        let prev_in_flight = self.shared.in_flight.fetch_add(1, Ordering::AcqRel);
        self.shared.notify_recovery_if_hung();
        if prev_in_flight == 0 && !self.shared.heartbeat_armed.load(Ordering::Acquire) {
            let _guard = lock_state(&self.shared);
            self.shared.wake.notify_one();
        }
        WorkGuard {
            shared: Arc::clone(&self.shared),
        }
    }

    #[cfg(test)]
    pub(crate) fn is_monitoring(&self) -> bool {
        self.shared.is_active()
    }

    #[cfg(test)]
    pub(crate) fn wakeups(&self) -> u64 {
        self.shared.wakeups.load(Ordering::Acquire)
    }
}

impl Drop for WorkGuard {
    fn drop(&mut self) {
        self.shared.touch_lock_free();
        self.shared.in_flight.fetch_sub(1, Ordering::AcqRel);
        self.shared.notify_recovery_if_hung();
    }
}

fn lock_state(shared: &Shared) -> std::sync::MutexGuard<'_, WatchState> {
    shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn watch_loop(shared: Arc<Shared>, config: WatchdogConfig) {
    let threshold_ms = config
        .threshold
        .as_millis()
        .max(1)
        .min(u128::from(u64::MAX)) as u64;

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
                if !shared.is_active() || state.active_hang.is_some() {
                    // Zero-wakeup park when completely idle or awaiting recovery.
                    state = shared
                        .wake
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    #[cfg(test)]
                    shared.wakeups.fetch_add(1, Ordering::Release);
                    continue;
                }
                let seq = shared.beat_seq.load(Ordering::Acquire);
                let last_ms = shared.last_beat_ms.load(Ordering::Acquire);
                let now_ms = shared.now_ms();
                let elapsed_ms = now_ms.saturating_sub(last_ms);
                if elapsed_ms >= threshold_ms {
                    let stalled_for = Duration::from_millis(elapsed_ms);
                    let started_at = Instant::now()
                        .checked_sub(stalled_for)
                        .unwrap_or_else(Instant::now);
                    let phase = shared.current_phase(&state);
                    break (Vec::new(), Some((seq, started_at, stalled_for, phase)));
                }
                let remaining = Duration::from_millis(threshold_ms - elapsed_ms);
                let (next_state, _) = shared
                    .wake
                    .wait_timeout(state, remaining)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                #[cfg(test)]
                shared.wakeups.fetch_add(1, Ordering::Release);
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

            // Dekker `SeqCst` publish while holding `state`: set `hang_active`
            // BEFORE checking `beat_seq`, so any concurrent provider progress
            // either (a) is observed here via `beat_seq != seq` and immediately
            // recorded as recovered, or (b) observes `hang_active == true` and
            // acquires `state` after us to record recovery.
            let mut state = lock_state(&shared);
            shared.hang_active.store(true, Ordering::SeqCst);
            if shared.beat_seq.load(Ordering::SeqCst) == seq && shared.is_active() {
                state.active_hang = Some(ActiveHang {
                    started_at,
                    report_path,
                });
            } else {
                shared.hang_active.store(false, Ordering::SeqCst);
                let recovered_phase = shared.current_phase(&state);
                state.pending_recoveries.push(PendingRecovery {
                    report_path,
                    duration: started_at.elapsed(),
                    phase: recovered_phase,
                });
            }
        }
    }
}

fn record_recovery(config: &WatchdogConfig, recovery: &PendingRecovery) {
    let secs = recovery.duration.as_secs_f64();
    let redacted_phase = config.redactor.redact_line(&recovery.phase);
    if let Some(report_path) = &recovery.report_path {
        let line = format!(
            "\nrecovered_at: {}\nrecovered_after_secs: {:.3}\n",
            chrono::Utc::now().to_rfc3339(),
            secs
        );
        if let Ok(mut file) = OpenOptions::new().append(true).open(report_path) {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
    }
    tracing::warn!(
        target: "moonmail::diagnostics",
        phase = %redacted_phase,
        recovered_secs = format_args!("{secs:.3}"),
        report = %recovery
            .report_path
            .as_ref()
            .map(|p| config.redactor.redact_line(&p.display().to_string()))
            .unwrap_or_else(|| "write-failed".to_owned()),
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
pub(super) fn latest_hang_reports(logs_dir: &Path) -> Vec<PathBuf> {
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
    write_private_file(&path, body.as_bytes())?;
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

        let guard = handle.enter_named("action:sync alice@example.com /Users/alice/mail");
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
    fn idle_mode_parks_with_zero_wakeups_and_no_false_hangs() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut watchdog = HangWatchdog::start(test_config(dir.path(), Duration::from_millis(40)))?;
        let handle = watchdog.handle();

        // Starts idle and incurs zero wakeups past the threshold.
        assert!(!handle.is_monitoring());
        thread::sleep(Duration::from_millis(140));
        assert_eq!(handle.wakeups(), 0);
        assert!(latest_hang_reports(dir.path()).is_empty());

        // Arm via beat, then disarm back to idle and confirm zero further wakeups.
        handle.beat();
        assert!(handle.is_monitoring());
        handle.set_idle();
        assert!(!handle.is_monitoring());
        thread::sleep(Duration::from_millis(30));
        let settled_wakeups = handle.wakeups();
        thread::sleep(Duration::from_millis(140));
        assert_eq!(
            handle.wakeups(),
            settled_wakeups,
            "idle watchdog must not wake while disarmed"
        );
        assert!(latest_hang_reports(dir.path()).is_empty());

        watchdog.stop();
        Ok(())
    }

    #[test]
    fn failed_report_write_does_not_busy_spin_retries() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        // Passing a regular file as logs_dir guarantees create_dir_all fails.
        let blocked_path = dir.path().join("not-a-dir");
        fs::write(&blocked_path, b"blocker")?;
        let mut watchdog =
            HangWatchdog::start(test_config(&blocked_path, Duration::from_millis(40)))?;
        let handle = watchdog.handle();

        let guard = handle.enter_action();
        thread::sleep(Duration::from_millis(180));
        // Even after >4x threshold, watchdog must have fired once and parked,
        // NOT busy-spun retries.
        let wakes = handle.wakeups();
        assert!(
            wakes <= 5,
            "watchdog spun on failed report write: {wakes} wakeups"
        );

        drop(guard);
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

    #[test]
    fn provider_hot_path_watchdog_overhead_bench() -> io::Result<()> {
        use std::hint::black_box;
        const ITERATIONS: usize = 50_000;

        // Baseline: provider loop without a watchdog attached.
        let none_handle: Option<WatchdogHandle> = None;
        let t_before = Instant::now();
        for i in 0..ITERATIONS {
            let guard = none_handle.as_ref().map(WatchdogHandle::enter_action);
            black_box(i);
            drop(guard);
        }
        let before = t_before.elapsed();

        // After: provider loop with a live HangWatchdog attached (active hot path).
        let dir = tempfile::tempdir()?;
        let mut watchdog = HangWatchdog::start(test_config(dir.path(), DEFAULT_HANG_THRESHOLD))?;
        let some_handle = Some(watchdog.handle());
        if let Some(h) = &some_handle {
            h.beat();
        }
        let t_after = Instant::now();
        for i in 0..ITERATIONS {
            let guard = some_handle.as_ref().map(WatchdogHandle::enter_action);
            black_box(i);
            drop(guard);
        }
        let after = t_after.elapsed();
        watchdog.stop();

        let before_ns = before.as_nanos() as f64 / (ITERATIONS as f64);
        let after_ns = after.as_nanos() as f64 / (ITERATIONS as f64);
        let delta_ns = after_ns - before_ns;
        eprintln!(
            "provider watchdog hot-path bench (n={ITERATIONS}): before={before_ns:.1} ns/op, after={after_ns:.1} ns/op, delta={delta_ns:+.1} ns/op"
        );
        // Must stay orders of magnitude below the 8.33 ms frame budget (< 50 us/op even under heavy load).
        assert!(
            delta_ns < 50_000.0,
            "watchdog hot-path overhead too high: {delta_ns:.1} ns/op"
        );
        Ok(())
    }
}
