//! Passes: how the app knows which window's chat a server speaks for. The
//! server is a program of the agent's, so what it says of itself proves
//! nothing; it shows a pass the app wrote for that window alone.
//!
//! The files are readable by the user's own programs, so this keeps a chat
//! from passing for another by its arguments, not a program set on it.

use {
    sha2::{Digest as _, Sha256},
    std::{
        io::Write as _,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    },
};

/// What a chat's tools show to speak for `window`, made from the app's
/// secret, so that an agent can't work out another chat's.
pub fn pass(secret: &str, window: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(secret.as_bytes());
    digest.update([0]);
    digest.update(window.as_bytes());
    hex(&digest.finalize()[..16])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The app's secret, the same at each launch, as chats outlive the app.
pub fn secret(file: &Path) -> Result<String, String> {
    let failed = |error: std::io::Error| format!("{}: {error}", file.display());
    match std::fs::read_to_string(file) {
        Ok(secret) if secret.len() == 64 => return Ok(secret),
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(failed(error)),
        _ => {},
    }
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|error| format!("no randomness: {error}"))?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    write_private(file, &hex(&bytes)).map_err(failed)?;
    // Another window's app may have written one at the same time.
    std::fs::read_to_string(file).map_err(failed)
}

/// Writes `text` where only the user reads it, from its first byte on, and
/// whole: another may be reading the one there.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let part: PathBuf = path.with_extension(format!(
        "{}-{}.part",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let written = options
        .open(&part)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_is_one_windows_and_the_secret_stays() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/app.key");
        let kept = secret(&file).unwrap();
        assert_eq!(secret(&file).unwrap(), kept, "the same at each launch");
        assert_ne!(pass(&kept, "window-1"), pass(&kept, "window-2"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
    }
}
