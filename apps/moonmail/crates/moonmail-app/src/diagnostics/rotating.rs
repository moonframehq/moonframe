//! Size-based rotating log file writer (`1 MiB × 4 files` by default).

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Default maximum size of one log file before rotation (1 MiB).
pub const DEFAULT_MAX_BYTES: u64 = 1024 * 1024;
/// Default total number of log files retained (active file + 3 rotated files = 4 MiB max).
pub const DEFAULT_MAX_FILES: usize = 4;
/// Default log filename inside Moonmail's logs directory.
pub const DEFAULT_LOG_FILE: &str = "moonmail.log";

/// Thread-safe size-rotating append-only file writer.
pub struct RotatingFile {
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
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self::with_limits(dir, DEFAULT_LOG_FILE, DEFAULT_MAX_BYTES, DEFAULT_MAX_FILES)
    }

    /// Create a rotating log writer with explicit file name, byte ceiling, and file count.
    pub fn with_limits(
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
    pub fn active_path(&self) -> PathBuf {
        self.dir.join(&self.file_name)
    }

    /// Path to rotated file `index` (1-based: `moonmail.log.1`, `moonmail.log.2`, ...).
    pub fn rotated_path(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{}.{index}", self.file_name))
    }

    /// Append a line (adding a trailing `\n` if absent), rotating beforehand if
    /// appending would exceed `max_bytes`.
    pub fn write_line(&self, line: &str) -> io::Result<()> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let needs_newline = !line.ends_with('\n');
        let incoming = line.len() as u64 + u64::from(needs_newline);

        if inner.file.is_none() {
            self.open_active(&mut inner)?;
        }

        if inner.size > 0 && inner.size.saturating_add(incoming) > self.max_bytes {
            self.rotate_locked(&mut inner)?;
        }

        let Some(file) = inner.file.as_mut() else {
            return Err(io::Error::other("log file handle missing after open"));
        };
        file.write_all(line.as_bytes())?;
        if needs_newline {
            file.write_all(b"\n")?;
        }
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
