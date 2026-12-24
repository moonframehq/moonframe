//! A message's files, saved and opened as the user clicks.

use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Opened with a click. Anything else is only saved: a window asks for this,
/// and an agent wrote the window, so nothing that could run is opened.
const SHOWN: &[&str] = &["gif", "heic", "jpeg", "jpg", "pdf", "png", "txt", "webp"];
#[cfg(target_os = "macos")]
const QUARANTINE: &str = "com.apple.quarantine";
/// How many of one name are kept beside each other.
const SAME: u32 = 1_000;

pub(crate) fn opens(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| SHOWN.contains(&extension.to_ascii_lowercase().as_str()))
}

/// `name`, which whoever sent the message chose, as a file's name alone.
pub(crate) fn safe(name: &str) -> String {
    let name: String = name
        .chars()
        // Marks that turn the direction make `gpj.exe` read `exe.jpg`.
        .filter(|char| !char.is_control() && !matches!(char, '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|char| if matches!(char, '/' | '\\' | ':') { '-' } else { char })
        .collect();
    let name = name.trim().trim_start_matches('.');
    if name.is_empty() {
        return "attachment".to_owned();
    }
    let count = name.chars().count();
    // Its end says what it is.
    name.chars().skip(count.saturating_sub(120)).collect()
}

/// Writes `bytes` in `folder` as `name`, or `name 2` beside one there.
pub(crate) fn save(folder: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let name = safe(name);
    let failed = |error: std::io::Error| format!("{}: {error}", folder.display());
    fs::create_dir_all(folder).map_err(failed)?;
    let (stem, end) = match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() => (stem, format!(".{end}")),
        _ => (name.as_str(), String::new()),
    };
    for count in 1..=SAME {
        let path = folder.join(match count {
            1 => name.clone(),
            count => format!("{stem} {count}{end}"),
        });
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                // Marked while still empty, so its bytes never are without.
                let saved = mark(&path).and_then(|()| file.write_all(bytes).map_err(failed));
                if let Err(error) = saved {
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            },
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {},
            Err(error) => return Err(failed(error)),
        }
    }
    Err(format!("{name}: too many files have this name"))
}

/// Marks the file at `path` as come from elsewhere, as a browser does, so
/// that macOS checks what is in it before it runs.
#[cfg(target_os = "macos")]
fn mark(path: &Path) -> Result<(), String> {
    let now = chrono::Utc::now().timestamp();
    let marked = Command::new("/usr/bin/xattr")
        .args(["-w", QUARANTINE, &format!("0081;{now:x};Moonframe;")])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match marked {
        Ok(status) if status.success() => Ok(()),
        _ => Err("macOS could not mark the file as downloaded, so it was not saved".to_owned()),
    }
}

#[cfg(not(target_os = "macos"))]
fn mark(_path: &Path) -> Result<(), String> {
    Ok(())
}

/// Shows the file at `path` in the system's app for it.
pub(crate) fn open(path: &Path) -> Result<(), String> {
    let program = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(program)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{program}: {error}"))?;
    child
        .wait()
        .map_err(|error| error.to_string())
        .and_then(|status| {
            status
                .success()
                .then_some(())
                .ok_or_else(|| "no app opens this file".to_owned())
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_name_from_mail_stays_in_its_folder() {
        assert_eq!(safe("../../.ssh/config"), "-..-.ssh-config");
        assert_eq!(safe("a\u{202e}fdp.exe\n"), "afdp.exe");
        assert_eq!(safe(" ... "), "attachment");
        assert!(safe(&format!("{}.pdf", "é".repeat(500))).ends_with(".pdf"));
    }

    #[test]
    fn one_already_there_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let first = save(dir.path(), "a.pdf", b"1").unwrap();
        let second = save(dir.path(), "a.pdf", b"2").unwrap();
        assert_eq!(fs::read(first).unwrap(), b"1");
        assert_eq!(second.file_name().unwrap(), "a 2.pdf");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_knows_it_came_from_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let file = save(dir.path(), "run.command", b"echo").unwrap();
        let mark = Command::new("/usr/bin/xattr")
            .args(["-p", QUARANTINE])
            .arg(file)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&mark.stdout).starts_with("0081;"));
    }

    #[test]
    fn only_what_is_looked_at_opens() {
        assert!(opens("Facture.PDF"));
        for name in ["a.app", "a.command", "a.pdf.exe", "a.html", "a", "a.svg"] {
            assert!(!opens(name), "{name}");
        }
    }
}
