//! Opening a file for reading: a plain local file only. A mod names the
//! paths, and FFmpeg would also take an address (`http:`, `concat:`, ...)
//! or a playlist naming other files (HLS, DASH, concat lists, image
//! sequences), so a probe could reach the network or read files nobody
//! picked. Only FFmpeg's `file` protocol is allowed, and only the demuxers
//! of single-file containers.

use {
    ffmpeg_next::{self as ffmpeg, Dictionary, format::context::Input},
    std::path::Path,
};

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
    ffmpeg::format::input_with_dictionary(&path, options)
        .map_err(|error| format!("{path}: {error}"))
}

/// Refuses anything but an absolute path to a file that is there.
fn check(path: &str) -> Result<(), String> {
    if !path.starts_with('/') {
        return Err(format!("{path}: not a local file's absolute path"));
    }
    if !Path::new(path).is_file() {
        return Err(format!("{path}: no such file"));
    }
    Ok(())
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
