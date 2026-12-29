//! Installing a release in place on macOS, Linux, and Windows: downloading
//! and checking its build against `SHA256SUMS` (and its signature where the
//! platform signs executables), staging it, and swapping/relaunching on quit.

// keep-sorted start
mod linux;
mod macos;
mod windows;
// keep-sorted end

use {
    super::{
        Release, Source, Target,
        release::{ANSWER, DOWNLOAD, agent},
    },
    sha2::{Digest as _, Sha256},
    std::{
        fmt::Write as _,
        fs,
        io::{self, Read as _},
        path::{Path, PathBuf},
        process::Command,
        sync::atomic::{AtomicBool, Ordering},
        time::{Duration, SystemTime},
    },
};

/// A staged update ready to install and relaunch once the current process quits.
#[derive(Debug)]
pub struct Staged {
    plan: Plan,
    /// Held until the swap is done: the helper that makes it removes it.
    lock: Lock,
}

#[derive(Debug)]
enum Plan {
    MacApp {
        new: PathBuf,
        target: PathBuf,
    },
    LinuxPrefix {
        staged_root: PathBuf,
        prefix: PathBuf,
        bin: String,
    },
    LinuxFlat {
        staged_root: PathBuf,
        root: PathBuf,
        exe: String,
    },
    WindowsInstaller {
        installer: PathBuf,
        root: PathBuf,
        exe: String,
    },
    WindowsZip {
        staged_root: PathBuf,
        root: PathBuf,
        exe: String,
    },
}

/// One update of an app at a time, whichever copy of it asks: a folder
/// beside the app (or in cache for a Windows installer), made atomically,
/// which also holds the staged files. Removed when dropped, unless handed to
/// the helper that applies the update.
#[derive(Debug)]
pub(super) struct Lock(Option<PathBuf>);

/// A lock older than this was left by an update that died half-way.
const STALE: Duration = Duration::from_secs(60 * 60);

impl Lock {
    pub(super) fn take(target: &Path) -> Result<Self, String> {
        let parent = target.parent().ok_or("the app has no folder")?;
        let name = format!(
            ".{}.updating",
            target.file_name().unwrap_or_default().to_string_lossy()
        );
        Self::take_in(parent, &name, target)
    }

    pub(super) fn take_in(parent: &Path, name: &str, label: &Path) -> Result<Self, String> {
        let path = parent.join(name);
        for _ in 0..2 {
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(Some(path))),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let stale = fs::metadata(&path)
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
                        .is_some_and(|age| age > STALE);
                    if !stale {
                        return Err("another copy of the app is installing an update".to_owned());
                    }
                    let _ = fs::remove_dir_all(&path);
                },
                Err(error) => {
                    return Err(format!(
                        "cannot write beside {} ({error}); download it from the release page",
                        label.display()
                    ));
                },
            }
        }
        Err(format!("cannot lock {}", path.display()))
    }

    pub(super) fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or(Path::new(""))
    }

    /// Hands the lock to whoever removes it later.
    pub(super) fn release_to_helper(mut self) -> PathBuf {
        self.0.take().unwrap_or_default()
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_dir_all(path);
        }
    }
}

/// Downloads `release`'s build, checks it against `SHA256SUMS` and platform
/// signatures, and stages it for relaunch. Blocks while downloading, telling
/// `progress` each new whole percent, if the server says how much is coming.
/// Gives up, leaving nothing behind, once `going` is false.
pub fn stage(
    release: &Release,
    source: &Source,
    going: &AtomicBool,
    mut progress: impl FnMut(u8),
) -> Result<Staged, String> {
    let target = source
        .target
        .as_ref()
        .ok_or("the app does not run from an installed copy")?;
    let asset = release
        .asset
        .as_ref()
        .ok_or("the release has no download for this platform")?;
    // Only a plain file name goes into a path.
    if asset.name.contains(['/', '\\']) || asset.name.starts_with('.') {
        return Err(format!("unexpected download name {:?}", asset.name));
    }
    let sums = release
        .sums
        .as_deref()
        .ok_or("the release has no SHA256SUMS checksums; download it from the release page")?;
    let work = tempfile::Builder::new()
        .prefix("update-")
        .tempdir_in(ensure(crate::paths::cache().join("updates"))?)
        .map_err(|error| format!("cannot make a download folder: {error}"))?;
    let file = work.path().join(&asset.name);
    tracing::info!("downloading {} to {}", asset.url, file.display());
    download(&asset.url, &file, going, &mut progress)?;
    verify(sums, &asset.name, &file)?;
    match target {
        Target::MacApp(bundle) => macos::stage(&file, &asset.name, work.path(), bundle),
        Target::LinuxPrefix { prefix, bin } => linux::stage_prefix(&file, work.path(), prefix, bin),
        Target::LinuxFlat { root, exe } => linux::stage_flat(&file, work.path(), root, exe),
        Target::WindowsDir { root, exe } => {
            windows::stage(&file, &asset.name, work.path(), root, exe)
        },
    }
}

/// Swaps or installs the staged update once this process exits, then opens the
/// updated app. The caller quits right after.
pub fn relaunch(staged: Staged) -> Result<(), String> {
    let Staged { plan, lock } = staged;
    match plan {
        Plan::MacApp { new, target } => macos::relaunch(&new, &target, lock),
        Plan::LinuxPrefix {
            staged_root,
            prefix,
            bin,
        } => linux::relaunch_prefix(&staged_root, &prefix, &bin, lock),
        Plan::LinuxFlat {
            staged_root,
            root,
            exe,
        } => linux::relaunch_flat(&staged_root, &root, &exe, lock),
        Plan::WindowsInstaller {
            installer,
            root,
            exe,
        } => windows::relaunch_installer(&installer, &root, &exe, lock),
        Plan::WindowsZip {
            staged_root,
            root,
            exe,
        } => windows::relaunch_zip(&staged_root, &root, &exe, lock),
    }
}

pub(super) fn ensure(dir: PathBuf) -> Result<PathBuf, String> {
    fs::create_dir_all(&dir)
        .map(|()| dir.clone())
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))
}

fn download(
    url: &str,
    to: &Path,
    going: &AtomicBool,
    progress: &mut dyn FnMut(u8),
) -> Result<(), String> {
    let response = agent(DOWNLOAD)
        .get(url)
        .call()
        .map_err(|error| format!("cannot download the update: {error}"))?;
    let total = response.body().content_length();
    let mut reader = response.into_body().into_reader();
    let mut file =
        fs::File::create(to).map_err(|error| format!("cannot write the update: {error}"))?;
    copy_telling(&mut reader, &mut file, total, going, progress)
        .map_err(|error| format!("the download failed: {error}"))
}

/// Copies `from` into `to`, telling `progress` each time the whole percent
/// of `total` grows, so a window redraws about a hundred times at most.
fn copy_telling(
    from: &mut dyn io::Read,
    to: &mut dyn io::Write,
    total: Option<u64>,
    going: &AtomicBool,
    progress: &mut dyn FnMut(u8),
) -> io::Result<()> {
    let total = total.filter(|total| *total > 0);
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    let mut told = None;
    loop {
        if !going.load(Ordering::Relaxed) {
            return Err(io::Error::other("it was cancelled"));
        }
        let n = match from.read(&mut buf) {
            Ok(0) => return to.flush(),
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        to.write_all(&buf[..n])?;
        done += n as u64;
        let Some(total) = total else {
            continue;
        };
        let percent = (done.saturating_mul(100) / total).min(100) as u8;
        if told != Some(percent) {
            told = Some(percent);
            progress(percent);
        }
    }
}

/// Checks `file` against its line in the release's `SHA256SUMS`.
fn verify(sums: &str, name: &str, file: &Path) -> Result<(), String> {
    let mut text = String::new();
    agent(ANSWER)
        .get(sums)
        .call()
        .map_err(|error| format!("cannot download SHA256SUMS: {error}"))?
        .into_body()
        .into_reader()
        .take(1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|error| format!("cannot read SHA256SUMS: {error}"))?;
    let want = expected_sum(&text, name)
        .ok_or_else(|| format!("SHA256SUMS does not list {name}"))?
        .to_ascii_lowercase();
    let got = sha256_file(file)?;
    if got != want {
        return Err(format!("{name} does not match its checksum"));
    }
    Ok(())
}

/// Lowercase hex SHA-256 of `file`, computed in pure Rust on every platform.
fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        fs::File::open(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|error| format!("cannot hash {}: {error}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}

/// `name`'s checksum in a `sha256sum` listing (`<hex>  <name>`, or
/// `<hex> *<name>` for binary mode).
fn expected_sum<'a>(listing: &'a str, name: &str) -> Option<&'a str> {
    listing.lines().find_map(|line| {
        let (sum, file) = line.split_once(char::is_whitespace)?;
        let file = file.trim_start();
        let file = file.strip_prefix('*').unwrap_or(file);
        (file == name && sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit()))
            .then_some(sum)
    })
}

pub(super) fn run(command: &mut Command) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|error| format!("cannot run {command:?}: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(stderr
        .lines()
        .rfind(|line| !line.trim().is_empty())
        .unwrap_or("it failed")
        .trim()
        .to_owned())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use {super::*, crate::relaunch::relaunch_args};

    #[test]
    fn reads_checksums() {
        let sum = "a".repeat(64);
        let listing = format!("{sum}  App.dmg\n{} *App.zip\n", "b".repeat(64));
        assert_eq!(expected_sum(&listing, "App.dmg"), Some(sum.as_str()));
        assert_eq!(
            expected_sum(&listing, "App.zip"),
            Some("b".repeat(64).as_str())
        );
        assert_eq!(expected_sum(&listing, "App"), None);
        assert_eq!(expected_sum("short  App.dmg", "App.dmg"), None);
    }

    #[test]
    fn hashes_files_with_sha256() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("hello.txt");
        fs::write(&path, b"hello\n").expect("write");
        assert_eq!(
            sha256_file(&path).expect("hash"),
            "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03"
        );
    }

    #[test]
    fn the_relaunch_keeps_names_and_makes_paths_absolute() {
        let cwd = Path::new("/home/me/work");
        let args = |list: &[&str]| -> Vec<std::ffi::OsString> {
            list.iter().map(std::ffi::OsString::from).collect()
        };
        // A profile named like a folder beside it stays a name.
        assert_eq!(
            relaunch_args(
                args(&[
                    "--profile",
                    "notes",
                    "--user",
                    "conf",
                    "--component",
                    "app",
                    "my-app"
                ]),
                Some(cwd)
            ),
            // Joined as the platform joins them: `\` on Windows.
            vec![
                "--profile".into(),
                "notes".into(),
                "--user".into(),
                cwd.join("conf").into_os_string(),
                "--component".into(),
                "app".into(),
                cwd.join("my-app").into_os_string(),
            ]
        );
        assert_eq!(
            relaunch_args(
                args(&["-psn_0_1234", "--background", "--user", "/abs"]),
                Some(cwd)
            ),
            args(&["--background", "--user", "/abs"])
        );
    }

    #[test]
    fn tells_each_new_percent_once() {
        let bytes = vec![7u8; 1024 * 1024];
        let total = Some(bytes.len() as u64);
        let going = AtomicBool::new(true);
        let mut told = Vec::new();
        let mut out = Vec::new();
        copy_telling(
            &mut bytes.as_slice(),
            &mut out,
            total,
            &going,
            &mut |percent| {
                told.push(percent);
            },
        )
        .expect("copies");
        assert_eq!(out, bytes);
        assert_eq!(told.last(), Some(&100));
        assert!(told.windows(2).all(|pair| pair[0] < pair[1]), "{told:?}");
        // Without a size there is nothing to tell.
        let mut unsized_told = Vec::new();
        copy_telling(
            &mut bytes.as_slice(),
            &mut io::sink(),
            None,
            &going,
            &mut |percent| {
                unsized_told.push(percent);
            },
        )
        .expect("copies");
        // Cancelled: it stops at the next piece.
        going.store(false, Ordering::Relaxed);
        copy_telling(
            &mut bytes.as_slice(),
            &mut io::sink(),
            None,
            &going,
            &mut |_| {},
        )
        .expect_err("stops");
        assert!(unsized_told.is_empty());
    }

    #[test]
    fn one_update_at_a_time() {
        let dir = tempfile::tempdir().expect("a folder");
        let target = dir.path().join("App.app");
        let lock = Lock::take(&target).expect("the first takes it");
        assert!(lock.path().ends_with(".App.app.updating"));
        let problem = Lock::take(&target).expect_err("the second waits");
        assert!(problem.contains("another copy"), "{problem}");
        drop(lock);
        let lock = Lock::take(&target).expect("free again once dropped");
        // Handed to the helper, it stays until the helper removes it.
        let path = lock.release_to_helper();
        assert!(path.is_dir());
    }

    #[test]
    fn refuses_in_place_update_without_checksums() {
        let source = Source {
            repo: "owner/app".to_owned(),
            version: "1.0.0".to_owned(),
            tag_prefixes: Vec::new(),
            asset_prefix: None,
            target: Some(Target::LinuxFlat {
                root: PathBuf::from("/tmp/app"),
                exe: "app".to_owned(),
            }),
        };
        let release = Release {
            version: "1.1.0".to_owned(),
            page: "https://example.com/release".to_owned(),
            asset: Some(super::super::release::Asset {
                name: "app-1.1.0-x86_64-unknown-linux-gnu.tar.gz".to_owned(),
                url: "https://example.com/app.tar.gz".to_owned(),
            }),
            sums: None,
            notes: Vec::new(),
        };
        assert!(!release.installable(&source));
        let err = stage(&release, &source, &AtomicBool::new(true), |_| {})
            .expect_err("must refuse without SHA256SUMS");
        assert!(err.contains("SHA256SUMS"), "{err}");
    }
}
