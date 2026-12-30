//! How an app's MCP server, a program an agent starts, asks the app that
//! runs: a Unix socket only the user can open, one line asked and one line
//! answered per connection. A thread waits on it, so nothing polls.

#[cfg(unix)]
mod deadline;
#[cfg(unix)]
pub use deadline::Deadline;

#[cfg(unix)]
use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    os::unix::{
        fs::{PermissionsExt as _, symlink},
        net::{UnixListener, UnixStream},
    },
    sync::atomic::AtomicU64,
    time::Duration,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Longest question read.
#[cfg(unix)]
const MAX_ASKED: u64 = 1024 * 1024;
/// How long a question may take to arrive, once connected.
#[cfg(unix)]
const ARRIVES: Duration = Duration::from_secs(5);

/// The socket `name` in a folder only the user can open, so no one else on
/// the machine can answer an app's agents, or ask its app, by taking the name
/// first. [`serve`] makes the folder, and both sides check it.
pub fn address(name: &str) -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let base = runtime
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(unix)]
    let folder = format!("moonframe-{}", rustix::process::geteuid().as_raw());
    #[cfg(not(unix))]
    let folder = "moonframe";
    base.join(folder).join(name)
}

/// An error unless the folder of `path` is a real one, the user's, and closed
/// to all others.
#[cfg(unix)]
pub(crate) fn private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    let folder = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let found = std::fs::symlink_metadata(folder)?;
    if found.is_dir()
        && found.uid() == rustix::process::geteuid().as_raw()
        && found.mode() & 0o077 == 0
    {
        return Ok(());
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        format!("{} is not the user's alone", folder.display()),
    ))
}

/// Whether `earlier` is a socket [`serve`] made beside `path`, in another run.
#[cfg(unix)]
fn left_over(earlier: &Path, path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt as _;
    let number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let named = earlier
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("moonframe-at-")?.strip_suffix(".sock"))
        .and_then(|name| name.split_once('-'))
        .is_some_and(|(pid, serial)| {
            number(pid) && number(serial) && pid != std::process::id().to_string()
        });
    named
        && earlier.parent() == path.parent()
        && std::fs::symlink_metadata(earlier).is_ok_and(|found| found.file_type().is_socket())
}

/// Questions being answered, until it is dropped.
pub struct Listening {
    /// Where agents ask, the same at every launch: a link to `own`.
    path: PathBuf,
    /// The socket itself, which no other listener has.
    own: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Listening {
    /// Where agents ask.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The socket behind it, this listener's alone.
    pub fn own(&self) -> &Path {
        &self.own
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Another may have taken the name over meanwhile, as a reload does.
        if std::fs::read_link(&self.path).is_ok_and(|to| to == self.own) {
            let _ = std::fs::remove_file(&self.path);
        }
        // Its thread sleeps until someone asks: one last time, to end.
        #[cfg(unix)]
        let _ = UnixStream::connect(&self.own);
        let _ = std::fs::remove_file(&self.own);
    }
}

/// Answers each line asked at `path` with what `answer` says, until what it
/// returns is dropped. A thread named `name` waits for questions, and each
/// is answered on its own, as one may wait on the user.
#[cfg(unix)]
pub fn serve(
    path: &Path,
    name: &str,
    answer: impl Fn(&str) -> String + Send + Sync + 'static,
) -> Result<Listening, String> {
    serve_streams(path, name, move |stream, stop| tell(stream, stop, &answer))
}

/// As [`serve`], for what is not lines: `talk` has each connection to itself,
/// on a thread of its own, and leaves it once the flag it is given is set.
#[cfg(unix)]
pub fn serve_streams(
    path: &Path,
    name: &str,
    talk: impl Fn(UnixStream, &AtomicBool) + Send + Sync + 'static,
) -> Result<Listening, String> {
    serve_limited(path, name, usize::MAX, talk)
}

/// Like [`serve_streams`], but drop additional connections while all
/// workers are busy. The accept loop owns one reference to the callback.
#[cfg(unix)]
pub fn serve_limited(
    path: &Path,
    name: &str,
    limit: usize,
    talk: impl Fn(UnixStream, &AtomicBool) + Send + Sync + 'static,
) -> Result<Listening, String> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let failed = |error: std::io::Error| format!("cannot listen for agents: {error}");
    if let Some(folder) = path.parent()
        && !folder.exists()
    {
        use std::os::unix::fs::DirBuilderExt as _;
        let made = std::fs::DirBuilder::new().mode(0o700).create(folder);
        // Another app of the user's may have just made it.
        if let Err(error) = made
            && error.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(failed(error));
        }
    }
    private(path).map_err(failed)?;
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let own = path.with_file_name(format!("moonframe-at-{}-{serial}.sock", std::process::id()));
    let _ = std::fs::remove_file(&own);
    let listener = UnixListener::bind(&own).map_err(failed)?;
    let stop = Arc::new(AtomicBool::new(false));
    let listening = Listening {
        path: path.to_owned(),
        own: own.clone(),
        stop: Arc::clone(&stop),
    };
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o600)).map_err(failed)?;
    let (talk, asked_name) = (Arc::new(talk), name.to_owned());
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else {
                    continue;
                };
                if Arc::strong_count(&talk) > limit {
                    continue;
                }
                let (talk, stop) = (Arc::clone(&talk), Arc::clone(&stop));
                let answering = std::thread::Builder::new()
                    .name(asked_name.clone())
                    .spawn(move || talk(stream, &stop));
                if let Err(error) = answering {
                    tracing::warn!("cannot answer an agent: {error}");
                }
            }
        })
        .map_err(failed)?;
    // The name last, over one left by an earlier launch or listener. Its
    // socket goes too, unless it is ours: that listener removes it itself,
    // once it was told through it to end.
    if let Ok(earlier) = std::fs::read_link(path)
        && left_over(&earlier, path)
    {
        let _ = std::fs::remove_file(earlier);
    }
    let _ = std::fs::remove_file(path);
    symlink(&own, path).map_err(failed)?;
    Ok(listening)
}

/// Reads the line asked on `stream`, and tells it what `answer` says.
#[cfg(unix)]
pub fn tell(stream: UnixStream, stop: &AtomicBool, answer: &dyn Fn(&str) -> String) {
    let mut asked = String::new();
    let heard =
        BufReader::new(Deadline::new(&stream, ARRIVES).take(MAX_ASKED)).read_line(&mut asked);
    if heard.is_err() || !asked.ends_with('\n') {
        return;
    }
    let told = answer(asked.trim_end());
    // Removed while it was looking: nothing more is told.
    if !stop.load(Ordering::SeqCst) {
        let _ = writeln!(Deadline::new(&stream, ARRIVES), "{told}");
    }
}

#[cfg(not(unix))]
pub fn serve(
    _path: &Path,
    _name: &str,
    _answer: impl Fn(&str) -> String + Send + Sync + 'static,
) -> Result<Listening, String> {
    Err("agents ask an app over a Unix socket so far".to_owned())
}

/// Whether an app listens at `path`.
pub fn answers(path: &Path) -> bool {
    #[cfg(unix)]
    return private(path).is_ok() && UnixStream::connect(path).is_ok();
    #[cfg(not(unix))]
    return path.exists();
}

/// A bounded round trip for signing. Recompute the remaining budget for
/// each read so even a peer sending one byte at a time must finish.
#[cfg(unix)]
pub fn ask_bounded(
    path: &Path,
    line: &str,
    timeout: Duration,
    limit: usize,
) -> std::io::Result<String> {
    use std::io::ErrorKind;
    private(path)?;
    let stream = UnixStream::connect(path)?;
    writeln!(Deadline::new(&stream, ARRIVES.min(timeout)), "{line}")?;
    let mut reply = Deadline::new(&stream, timeout);
    let mut answer = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let read = reply.read(&mut chunk)?;
        if read == 0 || answer.len() + read > limit {
            return Err(ErrorKind::InvalidData.into());
        }
        answer.extend_from_slice(&chunk[..read]);
        if answer.ends_with(b"\n") {
            return String::from_utf8(answer).map_err(|_| ErrorKind::InvalidData.into());
        }
    }
}

/// Asks the app at `path` one line, and its one-line answer; none when no
/// app listens there.
#[cfg(unix)]
pub fn ask(path: &Path, line: &str) -> std::io::Result<String> {
    private(path)?;
    let mut stream = UnixStream::connect(path)?;
    writeln!(stream, "{line}")?;
    let mut told = String::new();
    BufReader::new(stream).read_line(&mut told)?;
    if told.is_empty() {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(told.trim_end().to_owned())
}

#[cfg(not(unix))]
pub fn ask_bounded(
    _path: &Path,
    _line: &str,
    _timeout: std::time::Duration,
    _limit: usize,
) -> std::io::Result<String> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(unix))]
pub fn ask(_path: &Path, _line: &str) -> std::io::Result<String> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// As [`serve`] makes one: the user's alone.
    fn folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    #[test]
    fn a_busy_listener_refuses_excess_connections() {
        let dir = folder();
        let path = dir.path().join("limited.sock");
        let (ready, started) = std::sync::mpsc::channel();
        let _service = serve_limited(&path, "limited", 1, move |mut stream, _| {
            ready.send(()).unwrap();
            let mut byte = [0];
            let _ = stream.read_exact(&mut byte);
        })
        .unwrap();
        let _held = UnixStream::connect(&path).unwrap();
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut refused = UnixStream::connect(&path).unwrap();
        refused
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        assert_eq!(refused.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn signing_responses_have_a_size_and_time_budget() {
        let dir = folder();
        let path = dir.path().join("bounded.sock");
        let _service = serve(&path, "bounded", str::to_owned).unwrap();
        let timeout = Duration::from_secs(2);
        assert_eq!(ask_bounded(&path, "hi", timeout, 3).unwrap(), "hi\n");
        assert!(ask_bounded(&path, "hello", timeout, 3).is_err());
        assert!(ask_bounded(&path, "hi", Duration::ZERO, 3).is_err());
    }

    #[test]
    fn the_folder_is_made_for_the_user_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("own/a.sock");
        let _listening = serve(&path, "test", str::to_owned).unwrap();
        assert_eq!(ask(&path, "a").unwrap(), "a");
    }

    #[test]
    fn a_dropped_listener_answers_nobody_and_leaves_nothing() {
        let dir = folder();
        let path = dir.path().join("a.sock");
        let gone = Arc::new(());
        let say = |word: &'static str| {
            let held = Arc::clone(&gone);
            move |asked: &str| {
                let _held = &held;
                format!("{word} {asked}")
            }
        };
        // A reload starts the next one before the last is dropped.
        let first = serve(&path, "test", say("first")).unwrap();
        assert!(answers(&path));
        assert_eq!(ask(&path, "a").unwrap(), "first a");
        let second = serve(&path, "test", say("second")).unwrap();
        drop(first);
        assert_eq!(ask(&path, "b").unwrap(), "second b");
        drop(second);
        assert!(!answers(&path));
        assert!(ask(&path, "c").is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        // Their threads ended, and let go of what they held.
        for _ in 0..500 {
            if Arc::strong_count(&gone) == 1 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("a listener is still there");
    }

    #[test]
    fn a_folder_others_can_open_is_not_used() {
        let dir = folder();
        let path = dir.path().join("a.sock");
        let _listening = serve(&path, "test", str::to_owned).unwrap();
        assert!(answers(&path));
        let mode = |mode| std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(dir.path(), mode(0o777)).unwrap();
        assert!(!answers(&path));
        assert!(ask(&path, "a").is_err());
        assert!(serve(&path, "test", str::to_owned).is_err());
        std::fs::set_permissions(dir.path(), mode(0o700)).unwrap();
        // Nor is a link to a good one.
        let link = dir.path().with_extension("link");
        symlink(dir.path(), &link).unwrap();
        assert!(ask(&link.join("a.sock"), "a").is_err());
        std::fs::remove_file(link).unwrap();
    }

    #[test]
    fn taking_a_name_over_removes_only_a_socket_of_ours() {
        let dir = folder();
        let path = dir.path().join("a.sock");
        let old = dir.path().join("moonframe-at-0-7.sock");
        let _left = UnixListener::bind(&old).unwrap();
        let file = dir.path().join("moonframe-at-0-8.sock");
        let other = dir.path().join("notes.txt");
        for kept in [&file, &other] {
            std::fs::write(kept, "mine").unwrap();
        }
        for (target, stays) in [(&old, false), (&file, true), (&other, true)] {
            symlink(target, &path).unwrap();
            drop(serve(&path, "test", str::to_owned).unwrap());
            assert_eq!(target.exists(), stays, "{}", target.display());
        }
    }

    #[test]
    fn only_the_user_may_ask() {
        let dir = folder();
        let path = dir.path().join("a.sock");
        let listening = serve(&path, "test", str::to_owned).unwrap();
        let mode = std::fs::metadata(listening.own()).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }
}
