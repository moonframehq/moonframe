//! How an app's MCP server, a program an agent starts, asks the app that
//! runs: a Unix socket only the user can open, one line asked and one line
//! answered per connection. A thread waits on it, so nothing polls.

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
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let failed = |error: std::io::Error| format!("cannot listen for agents: {error}");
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
    let (answer, asked_name) = (Arc::new(answer), name.to_owned());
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
                let (answer, stop) = (Arc::clone(&answer), Arc::clone(&stop));
                let answering = std::thread::Builder::new()
                    .name(asked_name.clone())
                    .spawn(move || tell(stream, &stop, &*answer));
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
        && !earlier
            .to_string_lossy()
            .contains(&format!("moonframe-at-{}-", std::process::id()))
    {
        let _ = std::fs::remove_file(earlier);
    }
    let _ = std::fs::remove_file(path);
    symlink(&own, path).map_err(failed)?;
    Ok(listening)
}

/// Reads the line asked on `stream`, and tells it what `answer` says.
#[cfg(unix)]
fn tell(mut stream: UnixStream, stop: &AtomicBool, answer: &dyn Fn(&str) -> String) {
    let mut asked = String::new();
    let heard = stream
        .set_read_timeout(Some(ARRIVES))
        .and_then(|()| BufReader::new((&stream).take(MAX_ASKED)).read_line(&mut asked));
    if heard.is_err() || !asked.ends_with('\n') {
        return;
    }
    let told = answer(asked.trim_end());
    // Removed while it was looking: nothing more is told.
    if !stop.load(Ordering::SeqCst) {
        let _ = writeln!(stream, "{told}");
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
    return UnixStream::connect(path).is_ok();
    #[cfg(not(unix))]
    return path.exists();
}

/// Asks the app at `path` one line, and its one-line answer; none when no
/// app listens there.
#[cfg(unix)]
pub fn ask(path: &Path, line: &str) -> std::io::Result<String> {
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
pub fn ask(_path: &Path, _line: &str) -> std::io::Result<String> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_listener_answers_nobody_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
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
    fn only_the_user_may_ask() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.sock");
        let listening = serve(&path, "test", str::to_owned).unwrap();
        let mode = std::fs::metadata(listening.own()).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }
}
