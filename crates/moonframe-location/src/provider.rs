//! The provider: a thread waits on the socket, so nothing polls, and each
//! question is answered with one JSON line, `{ lat, lon, meters }` or
//! `{ error }`.

use {
    moonframe_core::Data,
    moonframe_providers::{Handle, Native},
    serde_json::json,
    std::{path::PathBuf, sync::Mutex},
};

/// The socket agents' tools ask on, once the provider listens.
static SOCKET: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Where `moonframe mcp location` asks, while an app here has the provider
/// and can answer.
pub fn socket() -> Option<PathBuf> {
    SOCKET.lock().ok()?.clone()
}

pub fn native() -> Box<dyn Native> {
    Box::new(Location)
}

struct Location;

impl Native for Location {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let listening = listen(host);
        if let Ok(mut socket) = SOCKET.lock() {
            *socket = listening.as_ref().ok().cloned();
        }
        host.publish_json(&match listening {
            Ok(_) => json!({ "available": true }),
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
fn listen(_host: &Handle) -> Result<PathBuf, String> {
    Err("only macOS tells where the computer is so far".to_owned())
}

#[cfg(target_os = "macos")]
fn listen(host: &Handle) -> Result<PathBuf, String> {
    if !crate::mac::bundled() {
        return Err("macOS tells only an app bundle where the Mac is".to_owned());
    }
    // The system's temporary folder is the user's own. The name stays the
    // same across launches, as chats, and the tools in them, outlive the app.
    let path = std::env::temp_dir().join(format!("moonframe-location-{:016x}.sock", name(host)));
    serve(&path, crate::mac::find)?;
    Ok(path)
}

/// This app's, by the folder of its provider.
#[cfg(target_os = "macos")]
fn name(host: &Handle) -> u64 {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    host.dir().hash(&mut hasher);
    hasher.finish()
}

/// Answers each connection to `path` with what `find` says, on a thread.
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn serve(
    path: &std::path::Path,
    find: impl Fn() -> Result<crate::Fix, String> + Send + 'static,
) -> Result<(), String> {
    use std::{
        io::Write as _,
        os::unix::{fs::PermissionsExt as _, net::UnixListener},
    };
    let failed = |error: std::io::Error| format!("cannot listen for agents: {error}");
    // One left by an earlier launch.
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).map_err(failed)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(failed)?;
    std::thread::Builder::new()
        .name("location".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    continue;
                };
                let answer = match find() {
                    Ok(fix) => json!({ "lat": fix.lat, "lon": fix.lon, "meters": fix.meters }),
                    Err(error) => json!({ "error": error }),
                };
                let _ = writeln!(stream, "{answer}");
            }
        })
        .map_err(failed)?;
    Ok(())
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
        serve(&path, move || {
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
    }
}
