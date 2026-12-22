//! The provider: a thread waits on the socket, so nothing polls, and each
//! question is answered with one JSON line, `{ lat, lon, meters }` or
//! `{ error }`.

use {
    moonframe_core::Data,
    moonframe_providers::{Handle, Native},
    serde_json::json,
    std::{
        path::PathBuf,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// Where agents' tools ask, and the socket behind it, while the provider
/// listens.
static SOCKET: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);

/// Where `moonframe mcp location` asks, while an app here has the provider
/// and can answer.
pub fn socket() -> Option<PathBuf> {
    SOCKET.lock().ok()?.as_ref().map(|(path, _)| path.clone())
}

pub fn native() -> Box<dyn Native> {
    Box::new(Location::default())
}

/// Listens while it is there: removing the provider ends what agents could
/// ask, of the chats already running too.
#[derive(Default)]
struct Location {
    listening: Option<Listening>,
}

/// Agents' questions being answered, until it is dropped.
#[cfg_attr(not(unix), allow(dead_code))]
struct Listening {
    /// Where agents ask, the same at every launch: a link to `own`.
    path: PathBuf,
    /// The socket itself, which no other listener has.
    own: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut socket) = SOCKET.lock()
            && socket.as_ref().is_some_and(|(_, own)| *own == self.own)
        {
            *socket = None;
        }
        // Another may have taken the name over meanwhile, as a reload does.
        if std::fs::read_link(&self.path).is_ok_and(|to| to == self.own) {
            let _ = std::fs::remove_file(&self.path);
        }
        // Its thread sleeps until someone asks: one last time, to end.
        #[cfg(unix)]
        let _ = std::os::unix::net::UnixStream::connect(&self.own);
        let _ = std::fs::remove_file(&self.own);
    }
}

impl Native for Location {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        host.publish_json(&match listen(host) {
            Ok(listening) => {
                if let Ok(mut socket) = SOCKET.lock() {
                    *socket = Some((listening.path.clone(), listening.own.clone()));
                }
                self.listening = Some(listening);
                json!({ "available": true })
            },
            Err(error) => json!({ "available": false, "error": error }),
        });
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    /// Nothing to do: only the host sends any, to say which project a
    /// terminal is in, as it tells every provider.
    fn receive(&mut self, _host: &Handle, _from: &str, _message: Data) {}
}

#[cfg(not(target_os = "macos"))]
fn listen(_host: &Handle) -> Result<Listening, String> {
    Err("only macOS tells where the computer is so far".to_owned())
}

#[cfg(target_os = "macos")]
fn listen(host: &Handle) -> Result<Listening, String> {
    if !crate::mac::bundled() {
        return Err("macOS tells only an app bundle where the Mac is".to_owned());
    }
    // The system's temporary folder is the user's own. The name stays the
    // same across launches, as chats, and the tools in them, outlive the app.
    let path = std::env::temp_dir().join(format!("moonframe-location-{:016x}.sock", name(host)));
    serve(&path, crate::mac::find)
}

/// This app's, by the folder of its provider.
#[cfg(target_os = "macos")]
fn name(host: &Handle) -> u64 {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    host.dir().hash(&mut hasher);
    hasher.finish()
}

/// Answers each connection to `path` with what `find` says, on a thread,
/// until what it returns is dropped.
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn serve(
    path: &std::path::Path,
    find: impl Fn() -> Result<crate::Fix, String> + Send + 'static,
) -> Result<Listening, String> {
    use std::{
        io::Write as _,
        os::unix::{
            fs::{PermissionsExt as _, symlink},
            net::UnixListener,
        },
        sync::atomic::AtomicU64,
    };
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
    std::thread::Builder::new()
        .name("location".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = stream else {
                    continue;
                };
                let answer = match find() {
                    Ok(fix) => json!({ "lat": fix.lat, "lon": fix.lon, "meters": fix.meters }),
                    Err(error) => json!({ "error": error }),
                };
                // Removed while it was looking: nothing more is told.
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let _ = writeln!(stream, "{answer}");
            }
        })
        .map_err(failed)?;
    // The name last, over one left by an earlier launch or provider. Its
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

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::Fix};

    #[test]
    fn the_tool_hears_what_the_app_finds() {
        let dir = tempfile::tempdir().unwrap();
        let asked = Mutex::new(0);
        let path = dir.path().join("a.sock");
        let listening = serve(&path, move || {
            let mut asked = asked.lock().unwrap();
            *asked += 1;
            if *asked == 1 {
                Ok(Fix {
                    lat: 48.8566,
                    lon: 2.3522,
                    meters: 35.4,
                })
            } else {
                Err("the user said no".to_owned())
            }
        })
        .unwrap();
        let found = crate::mcp::ask(&path).unwrap();
        assert!(found.contains("48.8566, 2.3522"), "{found}");
        assert!(found.contains("35 m"), "{found}");
        assert_eq!(crate::mcp::ask(&path).unwrap_err(), "the user said no");
        assert!(crate::mcp::ask(&dir.path().join("gone.sock")).is_err());
        drop(listening);
    }

    #[test]
    fn a_removed_provider_answers_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.sock");
        let gone = Arc::new(());
        let find = |error: &'static str| {
            let held = Arc::clone(&gone);
            move || {
                let _held = &held;
                Err(error.to_owned())
            }
        };
        // A reload starts the next one before the last is dropped.
        let first = serve(&path, find("first")).unwrap();
        assert_eq!(crate::mcp::ask(&path).unwrap_err(), "first");
        let second = serve(&path, find("second")).unwrap();
        drop(first);
        assert_eq!(crate::mcp::ask(&path).unwrap_err(), "second");
        drop(second);
        assert!(crate::mcp::ask(&path).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        // Their threads ended, and let go of what they held.
        for _ in 0..500 {
            if Arc::strong_count(&gone) == 1 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("a listener is still there");
    }
}
