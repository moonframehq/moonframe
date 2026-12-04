//! Opening a file for reading: a plain local file only. A mod names the
//! paths, and FFmpeg would also take an address (`http:`, `concat:`, ...)
//! or a playlist naming others, so a probe could reach the network or read
//! files nobody picked. Only FFmpeg's `file` protocol is allowed, for the
//! file and anything it names.

use {
    ffmpeg_next::{self as ffmpeg, Dictionary, format::context::Input},
    std::path::Path,
};

/// Opens `path` if it is a local file.
pub fn open(path: &str) -> Result<Input, String> {
    check(path)?;
    let mut options = Dictionary::new();
    options.set("protocol_whitelist", "file");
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
}
