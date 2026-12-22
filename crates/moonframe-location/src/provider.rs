//! The provider: a thread waits on the socket, so nothing polls, and each
//! question is answered with one JSON line, `{ lat, lon, meters }` or
//! `{ error }`.

use {
    moonframe_core::Data,
    moonframe_providers::{
        Handle, Native,
        mcp::socket::{self, Listening},
    },
    serde_json::json,
    std::{
        path::PathBuf,
        sync::{Mutex, PoisonError},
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

impl Drop for Location {
    fn drop(&mut self) {
        if let Some(listening) = &self.listening
            && let Ok(mut socket) = SOCKET.lock()
            && socket
                .as_ref()
                .is_some_and(|(_, own)| own == listening.own())
        {
            *socket = None;
        }
    }
}

impl Native for Location {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        host.publish_json(&match listen(host) {
            Ok(listening) => {
                if let Ok(mut socket) = SOCKET.lock() {
                    *socket = Some((listening.path().to_owned(), listening.own().to_owned()));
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

/// Answers each question at `path` with what `find` says, one at a time.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn serve(
    path: &std::path::Path,
    find: impl Fn() -> Result<crate::Fix, String> + Send + 'static,
) -> Result<Listening, String> {
    let find = Mutex::new(find);
    socket::serve(path, "location", move |_| {
        let find = find.lock().unwrap_or_else(PoisonError::into_inner);
        match find() {
            Ok(fix) => json!({ "lat": fix.lat, "lon": fix.lon, "meters": fix.meters }),
            Err(error) => json!({ "error": error }),
        }
        .to_string()
    })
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
}
