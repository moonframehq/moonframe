//! Opening a file for reading: a plain local file only. A mod names the
//! paths, and FFmpeg would also take an address (`http:`, `concat:`, ...)
//! or a playlist naming other files (HLS, DASH, concat lists, image
//! sequences), so a probe could reach the network or read files nobody
//! picked. Only FFmpeg's `file` protocol is allowed, and only the demuxers
//! of single-file containers.
//!
//! What a component names, the app checked first, and said which file it led
//! to. The engine knows such a file by a name that holds both ([`named`]), so
//! each opening, now or on a later seek or export, is of that file or fails.
//! The file is opened here, without following links, and FFmpeg is handed the
//! open file: nothing put at the path meanwhile is ever read.

use {
    ffmpeg_next::{self as ffmpeg, Dictionary, format::context::Input},
    serde_json::{Map, Value},
    std::{
        fs::{File, OpenOptions},
        os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
        path::Path,
    },
};

/// Between a path and the file it led to, in a name: no path holds it.
const LED_TO: char = '\0';

/// The demuxers allowed: movie and sound containers that read only their
/// own file (QuickTime's references to other files stay off, FFmpeg's
/// default).
const CONTAINERS: &str = "mov,matroska,avi,mpegts,mpeg,mxf,wav,w64,aiff,caf,mp3,flac,ogg,aac";

/// Renames the files of `message` that `real` tells of: each `path` at any
/// depth, and what `probe` lists. Only that message's files are held to it.
pub fn named(message: &mut Value, real: &Map<String, Value>) {
    let rename = |value: &mut Value| {
        let Some(path) = value.as_str() else {
            return;
        };
        if let Some(file) = real.get(path).and_then(Value::as_str) {
            *value = format!("{path}{LED_TO}{file}").into();
        }
    };
    match message {
        Value::Array(list) => list.iter_mut().for_each(|value| named(value, real)),
        Value::Object(fields) => {
            for (key, value) in fields {
                match (key.as_str(), value) {
                    ("path", value) => rename(value),
                    ("peaks", value) if value.is_string() => rename(value),
                    ("probe", Value::Array(paths)) => paths.iter_mut().for_each(rename),
                    ("probe", value) => rename(value),
                    (_, value) => named(value, real),
                }
            }
        },
        _ => {},
    }
}

/// The path in a file's name, as the app knows it.
pub fn path(name: &str) -> &str {
    name.split_once(LED_TO).map_or(name, |(path, _)| path)
}

/// The file a name stands for: the one it is held to, else its path.
pub fn file(name: &str) -> &str {
    name.split_once(LED_TO).map_or(name, |(_, file)| file)
}

/// Opens the file `name` stands for, if it is a local one.
pub fn open(name: &str) -> Result<Input, String> {
    let path = path(name);
    let file = local(name)?;
    let mut options = Dictionary::new();
    options.set("protocol_whitelist", "file");
    options.set("format_whitelist", CONTAINERS);
    // FFmpeg opens the open file again, by its number, so `file` may close.
    ffmpeg::format::input_with_dictionary(&format!("/dev/fd/{}", file.as_raw_fd()), options)
        .map_err(|error| format!("{path}: {error}"))
}

/// The open file `name` stands for: only an absolute path to a file that is
/// there, and the very one when the name says which.
fn local(name: &str) -> Result<File, String> {
    let path = path(name);
    if !path.starts_with('/') {
        return Err(format!("{path}: not a local file's absolute path"));
    }
    let opened = match name.split_once(LED_TO) {
        Some((_, real)) => exact(Path::new(real))
            .map_err(|error| format!("{path}: another file is there now ({error})"))?,
        // Without waiting: a pipe nobody writes to would never open.
        None => OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .map_err(|error| format!("{path}: {error}"))?,
    };
    if !opened.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(format!("{path}: no such file"));
    }
    Ok(opened)
}

/// Opens `real`, which had no link on its way, only if it still has none.
#[cfg(target_os = "macos")]
fn exact(real: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW_ANY)
        .open(real)
}

/// Opens `real`, which had no link on its way, only if it still has none:
/// the system says where the open file is.
#[cfg(not(target_os = "macos"))]
fn exact(real: &Path) -> std::io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(real)?;
    if std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))? != real {
        return Err(std::io::Error::other("a link leads elsewhere"));
    }
    Ok(file)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json, std::io::Read};

    #[test]
    fn only_local_files_are_read() {
        for path in [
            "http://example.com/a.mp4",
            "concat:/a.mp4|/b.mp4",
            "a.mp4",
            "/nowhere/at/all.mp4",
        ] {
            assert!(local(path).is_err(), "{path}");
        }
        assert!(local("/etc/hosts").is_ok());
    }

    /// `message`'s only file, as the engine names it once told it led to
    /// `real`.
    fn name(path: &Path, real: &Path) -> String {
        let mut message = json!({ "clip": { "path": path } });
        let real = json!({ path.to_str().unwrap(): real });
        named(&mut message, real.as_object().unwrap());
        message["clip"]["path"].as_str().unwrap().to_owned()
    }

    #[test]
    fn a_link_put_where_an_allowed_file_was_is_refused() {
        let dir = std::env::temp_dir().join(format!("moonframe-media-held-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("in")).unwrap();
        let dir = dir.canonicalize().unwrap();
        let (own, private) = (dir.join("in/own.mp4"), dir.join("private.mp4"));
        std::fs::write(&own, "own").unwrap();
        std::fs::write(&private, "private").unwrap();
        let link = |from: &Path, to: &Path| std::os::unix::fs::symlink(to, from).unwrap();
        let read = |name: &str| {
            let mut text = String::new();
            local(name)?.read_to_string(&mut text).unwrap();
            Ok::<_, String>(text)
        };
        // A link the user gave, to a file of theirs.
        let given = dir.join("given.mp4");
        link(&given, &own);
        let held = name(&given, &own);
        assert_eq!(
            (path(&held), file(&held)),
            (given.to_str().unwrap(), own.to_str().unwrap())
        );
        assert_eq!(read(&held).unwrap(), "own");
        // It leads elsewhere now: the file checked is read all the same, and
        // a request that names the path alone reads what is there.
        std::fs::remove_file(&given).unwrap();
        link(&given, &private);
        assert_eq!(read(&held).unwrap(), "own");
        assert_eq!(read(given.to_str().unwrap()).unwrap(), "private");
        // A link in the file's place, then in its folder's.
        std::fs::remove_file(&own).unwrap();
        link(&own, &private);
        assert!(read(&held).unwrap_err().contains("another file"));
        std::fs::remove_dir_all(dir.join("in")).unwrap();
        std::fs::create_dir(dir.join("other")).unwrap();
        std::fs::write(dir.join("other/own.mp4"), "private").unwrap();
        link(&dir.join("in"), &dir.join("other"));
        assert!(read(&held).unwrap_err().contains("another file"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_file_a_message_names_is_held() {
        let real = json!({ "/a": "/real/a", "/b": "/real/b" });
        let mut message = json!({
            "cut": { "shots": [{ "path": "/a" }], "music": [{ "path": "/b" }], "titles": [{ "text": "/a" }] },
            "probe": ["/a", "/c"],
            "peaks": "/b",
        });
        named(&mut message, real.as_object().unwrap());
        assert_eq!(
            file(message["cut"]["shots"][0]["path"].as_str().unwrap()),
            "/real/a"
        );
        assert_eq!(
            file(message["cut"]["music"][0]["path"].as_str().unwrap()),
            "/real/b"
        );
        assert_eq!(file(message["probe"][0].as_str().unwrap()), "/real/a");
        assert_eq!(file(message["peaks"].as_str().unwrap()), "/real/b");
        assert_eq!(message["probe"][1], json!("/c"));
        assert_eq!(message["cut"]["titles"][0]["text"], json!("/a"));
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
            assert!(open(path.to_str().unwrap()).is_err(), "{}", path.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
