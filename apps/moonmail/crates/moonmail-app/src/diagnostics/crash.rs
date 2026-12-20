//! Redacted crash report writer installed on Rust's panic hook.
//!
//! Writes `crash-<timestamp>-<pid>.txt` into Moonmail's logs directory, retains
//! the 5 newest reports, caps writes per run so panic loops cannot fill disk,
//! and chains to the previous panic hook.

use {
    super::{Profile, file_timestamp, prune_reports, redact::Redactor},
    std::{
        backtrace::Backtrace,
        fmt::Write as _,
        fs, io,
        panic::PanicHookInfo,
        path::{Path, PathBuf},
        sync::atomic::{AtomicUsize, Ordering},
    },
};

/// Maximum crash reports kept on disk across runs.
pub const MAX_CRASH_REPORTS: usize = 5;
/// Maximum crash reports written within a single process run.
const MAX_PER_RUN: usize = 5;
const CRASH_PREFIX: &str = "crash-";
const CRASH_SUFFIX: &str = ".txt";
const NOTED_MARKER: &str = "crash-noted";

/// Metadata stamped into every crash report.
#[derive(Clone, Debug)]
pub struct CrashContext {
    pub version: String,
    pub profile: Profile,
}

impl CrashContext {
    pub fn current(profile: Profile) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            profile,
        }
    }
}

/// Install the redacted crash panic hook writing to `logs_dir`, chaining to any
/// previously installed panic hook.
pub fn install(logs_dir: PathBuf, context: CrashContext) {
    static WRITTEN: AtomicUsize = AtomicUsize::new(0);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if WRITTEN.fetch_add(1, Ordering::Relaxed) < MAX_PER_RUN {
            let redactor = Redactor::new();
            let body = format_panic_report(&context, info, &redactor);
            let _ = write_crash_report(&logs_dir, &body, MAX_CRASH_REPORTS);
        }
        previous(info);
    }));
}

/// Format a redacted crash report from a [`PanicHookInfo`].
pub fn format_panic_report(
    context: &CrashContext,
    info: &PanicHookInfo<'_>,
    redactor: &Redactor,
) -> String {
    let payload = info.payload();
    let raw_message = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic with non-string payload".to_owned());
    let location = info
        .location()
        .map_or_else(|| "unknown".to_owned(), ToString::to_string);
    let thread = std::thread::current();
    let thread_name = thread.name().unwrap_or("unnamed");
    let backtrace = Backtrace::force_capture().to_string();

    build_report(
        context,
        &raw_message,
        &location,
        thread_name,
        &backtrace,
        redactor,
    )
}

/// Pure report formatter used by both the live hook and unit tests.
pub(crate) fn build_report(
    context: &CrashContext,
    raw_message: &str,
    location: &str,
    thread_name: &str,
    backtrace: &str,
    redactor: &Redactor,
) -> String {
    let mut raw = String::with_capacity(512 + backtrace.len());
    let _ = writeln!(raw, "Moonmail Crash Report");
    let _ = writeln!(raw, "timestamp: {}", chrono::Utc::now().to_rfc3339());
    let _ = writeln!(raw, "version: {}", context.version);
    let _ = writeln!(raw, "profile: {}", context.profile.as_str());
    let _ = writeln!(raw, "os: {}", std::env::consts::OS);
    let _ = writeln!(raw, "arch: {}", std::env::consts::ARCH);
    let _ = writeln!(raw, "thread: {thread_name}");
    let _ = writeln!(raw, "location: {location}");
    let _ = writeln!(raw, "payload: {raw_message}");
    let _ = writeln!(raw);
    let _ = writeln!(raw, "backtrace:");
    let _ = writeln!(raw, "{backtrace}");
    redactor.redact_text(&raw)
}

/// Write a crash report file into `logs_dir` and prune older reports to `keep`.
pub fn write_crash_report(logs_dir: &Path, body: &str, keep: usize) -> io::Result<PathBuf> {
    fs::create_dir_all(logs_dir)?;
    let path = next_crash_path(logs_dir);
    write_private_file(&path, body.as_bytes())?;
    prune_reports(logs_dir, CRASH_PREFIX, CRASH_SUFFIX, keep);
    Ok(path)
}

/// Check on startup whether a newer crash report exists than the one previously
/// recorded in `crash-noted`, returning its path and updating the marker.
pub fn note_unseen_crash(logs_dir: &Path) -> Option<PathBuf> {
    let newest = latest_crash_reports(logs_dir).into_iter().last()?;
    let newest_name = newest.file_name()?.to_string_lossy().into_owned();
    let marker_path = logs_dir.join(NOTED_MARKER);
    let already_noted = fs::read_to_string(&marker_path)
        .ok()
        .is_some_and(|saved| saved.trim() == newest_name);
    prune_reports(logs_dir, CRASH_PREFIX, CRASH_SUFFIX, MAX_CRASH_REPORTS);
    if already_noted {
        return None;
    }
    let _ = fs::write(&marker_path, format!("{newest_name}\n"));
    Some(newest)
}

/// List existing crash reports in `logs_dir`, oldest first.
pub fn latest_crash_reports(logs_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return Vec::new();
    };
    let mut reports: Vec<(std::time::SystemTime, String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !(name.starts_with(CRASH_PREFIX) && name.ends_with(CRASH_SUFFIX)) {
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

fn next_crash_path(logs_dir: &Path) -> PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let stamp = file_timestamp();
    let pid = std::process::id();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let candidate = logs_dir.join(format!("{CRASH_PREFIX}{stamp}-{pid}{CRASH_SUFFIX}"));
    if !candidate.exists() {
        candidate
    } else {
        logs_dir.join(format!("{CRASH_PREFIX}{stamp}-{pid}-{seq}{CRASH_SUFFIX}"))
    }
}

fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let mut options = fs::OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_report_redacts_payload_location_and_backtrace() {
        let context = CrashContext {
            version: "0.1.0".into(),
            profile: Profile::Normal,
        };
        let redactor = Redactor::with_home("/Users/alice");
        let text = build_report(
            &context,
            "IMAP failed for alice@example.com with Bearer ya29.secret_token_99999 on https://alice:pw@imap.example.org/INBOX?k=1",
            "/Users/alice/code/moonframe/apps/moonmail/src/provider.rs:42:5",
            "provider:mail",
            "   0: moonmail::sync\n             at /Users/alice/code/moonframe/src/sync.rs:10",
            &redactor,
        );
        assert!(text.contains("version: 0.1.0"), "{text}");
        assert!(text.contains("thread: provider:mail"), "{text}");
        assert!(text.contains("~/code/moonframe/"), "{text}");
        assert!(
            text.contains("https://imap.example.org/[REDACTED]"),
            "{text}"
        );
        assert!(!text.contains("alice@example.com"), "{text}");
        assert!(!text.contains("ya29.secret_token"), "{text}");
        assert!(!text.contains("/Users/alice"), "{text}");
        assert!(!text.contains(":pw@"), "{text}");
    }

    #[test]
    fn crash_reports_retain_only_newest_five_and_note_once() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        for i in 0..8 {
            let path = dir.path().join(format!("crash-20261219-00000{i}Z-100.txt"));
            fs::write(&path, format!("report {i}"))?;
        }
        let latest = write_crash_report(dir.path(), "report newest", MAX_CRASH_REPORTS)?;
        let remaining = latest_crash_reports(dir.path());
        assert_eq!(remaining.len(), MAX_CRASH_REPORTS);
        assert!(remaining.contains(&latest));

        // First startup check sees the newest crash; second check sees nothing new.
        assert_eq!(note_unseen_crash(dir.path()), Some(latest));
        assert_eq!(note_unseen_crash(dir.path()), None);
        Ok(())
    }
}
