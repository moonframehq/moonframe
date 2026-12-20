//! Size-based rotating log file writer (`1 MiB × 4 files` by default).
//!
//! Enforces a strict per-file ceiling: oversized lines are truncated on a UTF-8
//! character boundary so no file exceeds `max_bytes` and total disk usage stays
//! within `max_bytes * max_files`.

use std::{
    borrow::Cow,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Default maximum size of one log file before rotation (1 MiB).
const DEFAULT_MAX_BYTES: u64 = 1024 * 1024;
/// Default total number of log files retained (active file + 3 rotated files = 4 MiB max).
const DEFAULT_MAX_FILES: usize = 4;
/// Default log filename inside Moonmail's logs directory.
pub(super) const DEFAULT_LOG_FILE: &str = "moonmail.log";

const TRUNCATED_SUFFIX: &str = "...[truncated]";

/// Thread-safe size-rotating append-only file writer.
pub(super) struct RotatingFile {
    dir: PathBuf,
    file_name: String,
    max_bytes: u64,
    max_files: usize,
    inner: Mutex<Inner>,
}

struct Inner {
    file: Option<File>,
    size: u64,
}

impl RotatingFile {
    /// Create a rotating log writer in `dir` with default limits (1 MiB × 4 files).
    pub(super) fn new(dir: impl Into<PathBuf>) -> Self {
        Self::with_limits(dir, DEFAULT_LOG_FILE, DEFAULT_MAX_BYTES, DEFAULT_MAX_FILES)
    }

    fn with_limits(
        dir: impl Into<PathBuf>,
        file_name: impl Into<String>,
        max_bytes: u64,
        max_files: usize,
    ) -> Self {
        Self {
            dir: dir.into(),
            file_name: file_name.into(),
            max_bytes: max_bytes.max(1),
            max_files: max_files.max(1),
            inner: Mutex::new(Inner {
                file: None,
                size: 0,
            }),
        }
    }

    /// Path to the active log file.
    pub(super) fn active_path(&self) -> PathBuf {
        self.dir.join(&self.file_name)
    }

    fn rotated_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{}.{index}", self.file_name))
    }

    /// Append a line (adding a trailing `\n` if absent), bounding the line to
    /// `max_bytes` and rotating beforehand if appending would exceed `max_bytes`.
    pub(super) fn write_line(&self, line: &str) -> io::Result<()> {
        let bounded = bound_line(line, self.max_bytes as usize);
        let incoming = bounded.len() as u64;

        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if inner.file.is_none() {
            self.open_active(&mut inner)?;
        }

        if inner.size > 0 && inner.size.saturating_add(incoming) > self.max_bytes {
            self.rotate_locked(&mut inner)?;
        }

        let Some(file) = inner.file.as_mut() else {
            return Err(io::Error::other("log file handle missing after open"));
        };
        file.write_all(bounded.as_bytes())?;
        file.flush()?;
        inner.size = inner.size.saturating_add(incoming);
        Ok(())
    }

    fn open_active(&self, inner: &mut Inner) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let path = self.active_path();
        let file = open_private_append(&path)?;
        let size = file.metadata().map_or(0, |meta| meta.len());
        inner.file = Some(file);
        inner.size = size;
        Ok(())
    }

    fn rotate_locked(&self, inner: &mut Inner) -> io::Result<()> {
        // Close current handle before renaming (required on Windows).
        inner.file = None;
        inner.size = 0;

        let kept_backups = self.max_files.saturating_sub(1);
        if kept_backups == 0 {
            let _ = fs::remove_file(self.active_path());
        } else {
            // Remove oldest backup first so rename succeeds on Windows too.
            let _ = fs::remove_file(self.rotated_path(kept_backups));
            for index in (1..kept_backups).rev() {
                let from = self.rotated_path(index);
                let to = self.rotated_path(index + 1);
                if from.exists() {
                    let _ = fs::remove_file(&to);
                    fs::rename(&from, &to)?;
                }
            }
            let active = self.active_path();
            if active.exists() {
                let first = self.rotated_path(1);
                let _ = fs::remove_file(&first);
                fs::rename(&active, &first)?;
            }
        }

        self.open_active(inner)
    }
}

fn bound_line(line: &str, max_bytes: usize) -> Cow<'_, str> {
    let body = line.strip_suffix('\n').unwrap_or(line);
    if body.len().saturating_add(1) <= max_bytes {
        return if line.ends_with('\n') {
            Cow::Borrowed(line)
        } else {
            let mut out = String::with_capacity(body.len() + 1);
            out.push_str(body);
            out.push('\n');
            Cow::Owned(out)
        };
    }
    if max_bytes <= 1 {
        return Cow::Borrowed("\n");
    }
    let payload_budget = max_bytes - 1;
    if payload_budget <= TRUNCATED_SUFFIX.len() {
        let cut = floor_char_boundary(body, payload_budget);
        let mut out = String::with_capacity(cut + 1);
        out.push_str(&body[..cut]);
        out.push('\n');
        return Cow::Owned(out);
    }
    let keep = floor_char_boundary(body, payload_budget - TRUNCATED_SUFFIX.len());
    let mut out = String::with_capacity(keep + TRUNCATED_SUFFIX.len() + 1);
    out.push_str(&body[..keep]);
    out.push_str(TRUNCATED_SUFFIX);
    out.push('\n');
    Cow::Owned(out)
}

fn floor_char_boundary(text: &str, max_len: usize) -> usize {
    if max_len >= text.len() {
        return text.len();
    }
    let mut idx = max_len;
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn open_private_append(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_at_size_limit_and_retains_max_files() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let writer = RotatingFile::with_limits(dir.path(), "moonmail.log", 64, 4);

        for i in 0..20 {
            writer.write_line(&format!("entry-{i:02} padding-data-for-rotation"))?;
        }

        assert!(writer.active_path().is_file());
        assert!(writer.rotated_path(1).is_file());
        assert!(writer.rotated_path(2).is_file());
        assert!(writer.rotated_path(3).is_file());
        assert!(!writer.rotated_path(4).exists());

        for path in [
            writer.active_path(),
            writer.rotated_path(1),
            writer.rotated_path(2),
            writer.rotated_path(3),
        ] {
            let len = fs::metadata(&path)?.len();
            assert!(len <= 64, "{} exceeded limit: {len} bytes", path.display());
        }

        let active_text = fs::read_to_string(writer.active_path())?;
        assert!(active_text.contains("entry-19"), "{active_text}");
        Ok(())
    }

    #[test]
    fn oversized_lines_are_truncated_to_preserve_total_disk_cap() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let max_bytes = 64u64;
        let max_files = 4usize;
        let writer = RotatingFile::with_limits(dir.path(), "moonmail.log", max_bytes, max_files);

        for i in 0..8 {
            let huge = format!("event-{i} {}", "é".repeat(120));
            writer.write_line(&huge)?;
        }

        let mut total = 0u64;
        for path in [
            writer.active_path(),
            writer.rotated_path(1),
            writer.rotated_path(2),
            writer.rotated_path(3),
        ] {
            let len = fs::metadata(&path)?.len();
            assert!(
                len <= max_bytes,
                "{} exceeded per-file cap: {len} > {max_bytes}",
                path.display()
            );
            total += len;
        }
        assert!(total <= max_bytes * (max_files as u64));
        let active = fs::read_to_string(writer.active_path())?;
        assert!(active.contains(TRUNCATED_SUFFIX), "{active}");
        Ok(())
    }

    #[test]
    fn reopens_existing_file_and_preserves_size_accounting() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        {
            let first = RotatingFile::with_limits(dir.path(), "moonmail.log", 40, 3);
            first.write_line("0123456789012345678901234")?; // 26 bytes
        }
        {
            let second = RotatingFile::with_limits(dir.path(), "moonmail.log", 40, 3);
            second.write_line("abcdefghijklmnopqrstuvwxy")?; // 26 bytes -> rotates first!
        }
        assert!(dir.path().join("moonmail.log.1").is_file());
        assert!(
            fs::read_to_string(dir.path().join("moonmail.log.1"))?
                .contains("0123456789012345678901234")
        );
        assert!(
            fs::read_to_string(dir.path().join("moonmail.log"))?
                .contains("abcdefghijklmnopqrstuvwxy")
        );
        Ok(())
    }
}
