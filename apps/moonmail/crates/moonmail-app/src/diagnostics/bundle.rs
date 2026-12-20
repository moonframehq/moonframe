//! Redacted diagnostics summary and bug-report bundle collector.

use {
    super::{
        Profile, crash::latest_crash_reports, redact::Redactor, rotating::DEFAULT_LOG_FILE,
        watchdog::latest_hang_reports, write_private_file,
    },
    std::{
        fmt::Write as _,
        fs, io,
        path::{Path, PathBuf},
    },
};

/// Maximum tail bytes copied from `moonmail.log` into a bug-report bundle.
const MAX_LOG_TAIL_BYTES: usize = 256 * 1024;
/// Maximum bytes copied from a single crash or hang report into a bundle.
const MAX_REPORT_BYTES: usize = 128 * 1024;

/// High-level diagnostic status suitable for terminal output or bug reports.
#[derive(Clone, Debug)]
pub(crate) struct DiagnosticsSummary {
    version: String,
    profile: Profile,
    os: &'static str,
    arch: &'static str,
    logs_dir: PathBuf,
    log_file: PathBuf,
    log_bytes: u64,
    crash_reports: Vec<PathBuf>,
    hang_reports: Vec<PathBuf>,
}

impl DiagnosticsSummary {
    pub(crate) fn gather(logs_dir: &Path, profile: Profile) -> Self {
        let log_file = logs_dir.join(DEFAULT_LOG_FILE);
        let log_bytes = fs::metadata(&log_file).map_or(0, |meta| meta.len());
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            profile,
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            logs_dir: logs_dir.to_owned(),
            log_file,
            log_bytes,
            crash_reports: latest_crash_reports(logs_dir),
            hang_reports: latest_hang_reports(logs_dir),
        }
    }

    /// Format a redacted human-readable summary.
    pub(crate) fn render(&self, redactor: &Redactor) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "Moonmail Diagnostics Summary");
        let _ = writeln!(out, "version: {}", self.version);
        let _ = writeln!(out, "profile: {}", self.profile.as_str());
        let _ = writeln!(out, "os: {}", self.os);
        let _ = writeln!(out, "arch: {}", self.arch);
        let _ = writeln!(out, "logs_dir: {}", self.logs_dir.display());
        let _ = writeln!(
            out,
            "active_log: {} ({} bytes)",
            self.log_file.display(),
            self.log_bytes
        );
        let _ = writeln!(out, "crash_reports: {}", self.crash_reports.len());
        if let Some(latest) = self.crash_reports.last() {
            let _ = writeln!(out, "latest_crash: {}", latest.display());
        }
        let _ = writeln!(out, "hang_reports: {}", self.hang_reports.len());
        if let Some(latest) = self.hang_reports.last() {
            let _ = writeln!(out, "latest_hang: {}", latest.display());
        }
        redactor.redact_text(&out)
    }
}

/// Write a single self-contained, re-redacted text bug-report bundle to `output`
/// with owner-only (`0600`) permissions on Unix.
pub(crate) fn write_bundle(
    logs_dir: &Path,
    profile: Profile,
    output: &Path,
    redactor: &Redactor,
) -> io::Result<PathBuf> {
    let summary = DiagnosticsSummary::gather(logs_dir, profile);
    let mut bundle = String::with_capacity(4096);
    bundle.push_str(&summary.render(redactor));

    if let Some(latest_crash) = summary.crash_reports.last() {
        bundle.push_str("\n=== Latest Crash Report ===\n");
        bundle.push_str(&read_capped_tail(latest_crash, MAX_REPORT_BYTES));
        bundle.push('\n');
    }

    if let Some(latest_hang) = summary.hang_reports.last() {
        bundle.push_str("\n=== Latest Hang Report ===\n");
        bundle.push_str(&read_capped_tail(latest_hang, MAX_REPORT_BYTES));
        bundle.push('\n');
    }

    if summary.log_file.is_file() {
        bundle.push_str("\n=== Recent Log Tail ===\n");
        bundle.push_str(&read_capped_tail(&summary.log_file, MAX_LOG_TAIL_BYTES));
        bundle.push('\n');
    }

    // Defense-in-depth: pass the entire assembled bundle through the redactor again.
    let redacted = redactor.redact_text(&bundle);
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    write_private_file(output, redacted.as_bytes())?;
    Ok(output.to_owned())
}

fn read_capped_tail(path: &Path, max_bytes: usize) -> String {
    let Ok(bytes) = fs::read(path) else {
        return "(unreadable)".to_owned();
    };
    let slice = if bytes.len() > max_bytes {
        &bytes[bytes.len() - max_bytes..]
    } else {
        &bytes[..]
    };
    String::from_utf8_lossy(slice).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_collects_logs_crashes_and_hangs_with_full_redaction_and_0600_mode() -> io::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let logs = dir.path().join("logs");
        fs::create_dir_all(&logs)?;
        fs::write(
            logs.join(DEFAULT_LOG_FILE),
            "2026-12-19T20:00:00Z INFO sync: alice@example.com password=\"hunter'sword\" mail_password=pass'word123 Cookie: sid=\"abc987\"; csrf=\"tok99\"\n",
        )?;
        fs::write(
            logs.join("crash-20261219-200001Z-1.txt"),
            "payload: /Users/alice/secret.eml password=hunter2\n",
        )?;
        fs::write(
            logs.join("hang-20261219-200002Z-1.txt"),
            "last_phase: sync https://alice:pw@imap.example.org/INBOX\n",
        )?;

        let out = dir.path().join("bug-report.txt");
        let redactor = Redactor::with_home("/Users/alice");
        write_bundle(&logs, Profile::Normal, &out, &redactor)?;
        let text = fs::read_to_string(&out)?;

        assert!(text.contains("Moonmail Diagnostics Summary"), "{text}");
        assert!(text.contains("=== Latest Crash Report ==="), "{text}");
        assert!(text.contains("=== Latest Hang Report ==="), "{text}");
        assert!(text.contains("=== Recent Log Tail ==="), "{text}");
        assert!(
            text.contains("https://imap.example.org/[REDACTED]"),
            "{text}"
        );
        assert!(!text.contains("alice@example.com"), "{text}");
        assert!(!text.contains("hunter'sword"), "{text}");
        assert!(!text.contains("word123"), "{text}");
        assert!(!text.contains("abc987"), "{text}");
        assert!(!text.contains("tok99"), "{text}");
        assert!(!text.contains("hunter2"), "{text}");
        assert!(!text.contains("/Users/alice"), "{text}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&out)?.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "expected 0600 bundle mode, got {mode:o}");
        }
        Ok(())
    }
}
