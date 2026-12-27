//! Opening a file for reading: a plain local file only. A mod names the
//! paths, and FFmpeg would also take an address (`http:`, `concat:`, ...)
//! or a playlist naming other files (HLS, DASH, concat lists, image
//! sequences), so a probe could reach the network or read files nobody
//! picked. Only FFmpeg's `file` protocol is allowed, and only the demuxers
//! of single-file containers.
//!
//! What a component names, the app checked first, and said which file it led
//! to ([`hold`]). A link put there since leads elsewhere, so each opening
//! looks again: a file is opened anew by a seek, an export, or an engine that
//! starts again.

use {
    ffmpeg_next::{self as ffmpeg, Dictionary, format::context::Input},
    std::{
        collections::HashMap,
        path::{Path, PathBuf},
        sync::{LazyLock, Mutex, PoisonError},
    },
};

/// The file each path a component named led to when the app let it.
static HELD: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Mutex::default);

/// Opens `path` from now on only while it leads to `real`.
pub fn hold(path: &str, real: &str) {
    HELD.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(path.to_owned(), real.into());
}

/// The demuxers allowed: movie and sound containers that read only their
/// own file (QuickTime's references to other files stay off, FFmpeg's
/// default).
const CONTAINERS: &str = "mov,matroska,avi,mpegts,mpeg,mxf,wav,w64,aiff,caf,mp3,flac,ogg,aac";

/// Opens `path` if it is a local file.
pub fn open(path: &str) -> Result<Input, String> {
    check(path)?;
    let mut options = Dictionary::new();
    options.set("protocol_whitelist", "file");
    options.set("format_whitelist", CONTAINERS);
    let input = ffmpeg::format::input_with_dictionary(&path, options)
        .map_err(|error| format!("{path}: {error}"))?;
    // Again, for a link put there between the look and the opening.
    held(path)?;
    Ok(input)
}

/// Refuses a path that leads elsewhere than the app was told.
fn held(path: &str) -> Result<(), String> {
    let held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(real) = held.get(path) else {
        return Ok(());
    };
    if Path::new(path).canonicalize().ok().as_ref() != Some(real) {
        return Err(format!("{path}: another file is there now"));
    }
    Ok(())
}

/// Refuses anything but an absolute path to a file that is there.
fn check(path: &str) -> Result<(), String> {
    if !path.starts_with('/') {
        return Err(format!("{path}: not a local file's absolute path"));
    }
    if !Path::new(path).is_file() {
        return Err(format!("{path}: no such file"));
    }
    held(path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::check;

    #[test]
    fn only_local_files_are_read() {
        for path in [
            "http://example.com/a.mp4",
            "concat:/a.mp4|/b.mp4",
            "a.mp4",
            "/nowhere/at/all.mp4",
        ] {
            assert!(check(path).is_err(), "{path}");
        }
        assert!(check("/etc/hosts").is_ok());
    }

    #[test]
    fn a_link_put_where_an_allowed_file_was_is_refused() {
        let dir = std::env::temp_dir().join(format!("moonframe-media-held-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let (own, private) = (dir.join("own.mp4"), dir.join("private.mp4"));
        std::fs::write(&own, "").unwrap();
        std::fs::write(&private, "").unwrap();
        let path = own.to_str().unwrap();
        super::hold(path, path);
        assert!(check(path).is_ok());
        std::fs::remove_file(&own).unwrap();
        std::os::unix::fs::symlink(&private, &own).unwrap();
        assert!(check(path).unwrap_err().contains("another file"));
        // The app looked again, and lets it.
        super::hold(path, private.to_str().unwrap());
        assert!(check(path).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn playlists_naming_other_files_are_refused() {
        ffmpeg_next::init().unwrap();
        let dir = std::env::temp_dir().join(format!("moonframe-media-hls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let playlist = dir.join("list.m3u8");
        std::fs::write(
            &playlist,
            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n/etc/hosts\n#EXT-X-ENDLIST\n",
        )
        .unwrap();
        let concat = dir.join("list.ffconcat");
        std::fs::write(&concat, "ffconcat version 1.0\nfile /etc/hosts\n").unwrap();
        for path in [&playlist, &concat] {
            assert!(
                super::open(path.to_str().unwrap()).is_err(),
                "{}",
                path.display()
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
