//! The `new-session` command a terminal starts with, written for tmux's
//! `source-file` to a file only the user can read, so its variables never
//! show in the process list.

use {
    moonframe_terminal::Open,
    std::{
        fs::{self, DirBuilder, OpenOptions},
        io::{self, Write as _},
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    },
};

/// The `new-session` line for session `name`, every word quoted.
pub(super) fn new_session(name: &str, open: &Open, cwd: Option<&Path>) -> String {
    let cols = open.size.cols.max(1).to_string();
    let rows = open.size.rows.max(1).to_string();
    let mut words: Vec<String> = [
        "new-session",
        "-d",
        "-P",
        "-F",
        "#{pane_id}",
        "-s",
        name,
        "-x",
        &cols,
        "-y",
        &rows,
        "-e",
        "COLORTERM=truecolor",
        "-e",
        "FORCE_HYPERLINK=1",
    ]
    .iter()
    .map(|word| quote(word))
    .collect();
    for (variable, value) in &open.env {
        words.push(quote("-e"));
        words.push(quote(&format!("{variable}={value}")));
    }
    if let Some(cwd) = cwd {
        words.push(quote("-c"));
        words.push(quote(&cwd.to_string_lossy()));
    }
    let mut line = words.join(" ");
    line.push('\n');
    line
}

/// `word` as tmux's configuration reads it back unchanged: in double
/// quotes, with what it would expand or end on escaped.
pub(super) fn quote(word: &str) -> String {
    let mut quoted = String::with_capacity(word.len() + 2);
    quoted.push('"');
    for char in word.chars() {
        match char {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '$' => quoted.push_str("\\$"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// A file only the user can read, in a folder only they can open, removed
/// with its folder when dropped.
pub(super) struct Private {
    dir: PathBuf,
    file: PathBuf,
}

impl Private {
    pub(super) fn write(text: &str) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        // The time as well: a crash may have left the folder of an earlier
        // process that had the same id.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "moonframe-tmux-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let folder = DirBuilder::new();
        #[cfg(unix)]
        let folder = {
            let mut folder = folder;
            std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
            folder
        };
        // A folder of that name made by another user is refused here.
        folder.create(&dir)?;
        let private = Self {
            file: dir.join("start.conf"),
            dir,
        };
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&private.file)?.write_all(text.as_bytes())?;
        Ok(private)
    }

    pub(super) fn path(&self) -> &Path {
        &self.file
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
        let _ = fs::remove_dir(&self.dir);
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::Private, std::os::unix::fs::PermissionsExt as _};

    #[test]
    fn the_start_file_is_the_users_alone_and_goes_when_dropped() {
        let private = Private::write("new-session\n").unwrap();
        let path = private.path().to_owned();
        let dir = path.parent().unwrap().to_owned();
        let mode =
            |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&dir), 0o700);
        drop(private);
        assert!(!path.exists() && !dir.exists());
    }

    #[test]
    fn a_word_is_quoted_so_tmux_reads_it_back_unchanged() {
        assert_eq!(super::quote("a\"b$c\\d\n"), "\"a\\\"b\\$c\\\\d\\n\"");
    }
}
