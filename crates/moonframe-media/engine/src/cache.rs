//! Where what is made from a file is kept: a folder per file, named by its
//! path, size and change time, so an edited file gets a fresh one.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// The folder everything is cached under: `MOONFRAME_MEDIA_CACHE`, else the
/// user's caches.
pub fn root() -> PathBuf {
    if let Some(dir) = std::env::var_os("MOONFRAME_MEDIA_CACHE") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let caches = if cfg!(target_os = "macos") {
        home.join("Library/Caches")
    } else {
        std::env::var_os("XDG_CACHE_HOME").map_or_else(|| home.join(".cache"), PathBuf::from)
    };
    caches.join("moonframe/media")
}

/// The folder for `path`'s thumbnails and peaks, made if missing.
pub fn folder(path: &str) -> Result<PathBuf, String> {
    let (path, file) = (crate::input::path(path), crate::input::file(path));
    let meta = fs::metadata(file).map_err(|error| format!("{path}: {error}"))?;
    let changed = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    let key = fnv(format!("{file}\0{}\0{changed}", meta.len()).as_bytes());
    let dir = root().join(format!("{key:016x}"));
    private_dirs(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    Ok(dir)
}

/// Makes `dir` and the folders above it that are missing readable by this
/// user alone (0700): thumbnails and peaks show what a user films.
fn private_dirs(dir: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// FNV-1a: stable across builds, unlike the standard hasher.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A name no other writer uses: this process, a count and the time.
pub fn unique() -> String {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.subsec_nanos());
    format!(
        "{}-{}-{nanos}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Writes `bytes` to `path` whole or not at all: a reader never sees half,
/// and two writers (two apps probing one file) never share a partial file.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.partial", unique()));
    let partial = path.with_file_name(name);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    // Readable by this user alone.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&partial)
        .and_then(|mut file| file.write_all(bytes))
        .and_then(|()| fs::rename(&partial, path));
    if written.is_err() {
        let _ = fs::remove_file(&partial);
    }
    written.map_err(|error| format!("{}: {error}", path.display()))
}

/// A folder only this process can write in, made beside `path` (in its
/// folder): what a movie is written into before it is moved into place, so
/// nobody else can plant a link where it is written.
pub fn private_folder(path: &Path) -> Result<PathBuf, String> {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.export", unique()));
    let folder = path.with_file_name(name);
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(&folder)
        .map_err(|error| format!("{}: {error}", folder.display()))?;
    Ok(folder)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::fnv;

    #[test]
    fn writes_never_share_a_partial_file() {
        let dir = std::env::temp_dir().join(format!("moonframe-media-cache-{}", super::unique()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("thumbs.json");
        super::write(&file, b"one").unwrap();
        super::write(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "no partial file left"
        );
        let folder = super::private_folder(&dir.join("cut.mp4")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_are_stable() {
        assert_eq!(fnv(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
