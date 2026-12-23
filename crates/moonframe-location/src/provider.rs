//! The provider: a thread waits on the socket, so nothing polls, and each
//! question is answered with one JSON line, `{ lat, lon, meters }` or
//! `{ error }`. A component the settings name in `components` may ask too,
//! with `{ find = true, id? }`, and hears `{ reply, action, ok, lat, lon,
//! meters | error }`.

use {
    crate::{Fix, Problem},
    moonframe_core::Data,
    moonframe_providers::{
        Handle, Native,
        mcp::socket::{self, Listening},
    },
    serde_json::json,
    std::{
        collections::BTreeMap,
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
struct Location {
    listening: Option<Listening>,
    /// The components that may ask, each with the mods whose own it is:
    /// `window-*/trip-map`.
    components: Vec<String>,
    find: Find,
}

/// Finds one position; waits for it.
type Find = fn() -> Result<Fix, Problem>;

impl Default for Location {
    fn default() -> Self {
        Self {
            listening: None,
            components: Vec::new(),
            find,
        }
    }
}

#[cfg(target_os = "macos")]
fn find() -> Result<Fix, Problem> {
    if !crate::mac::bundled() {
        return Err(Problem::Unavailable);
    }
    crate::mac::find()
}

#[cfg(not(target_os = "macos"))]
fn find() -> Result<Fix, Problem> {
    Err(Problem::Unavailable)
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
        self.components = components(host.settings());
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

    /// Answers a component that asks for the position. The host sends other
    /// messages, to say which project a terminal is in, as it tells every
    /// provider.
    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if message.get("find") != Some(&Data::Bool(true)) {
            return;
        }
        let id = message.get("id").and_then(Data::as_str).unwrap_or("find");
        let id = id.to_owned();
        if !self.components.iter().any(|one| names(one, from)) {
            let why = "providers/location's `components` does not list it for this mod".to_owned();
            host.send(from, reply(id, Err(why)));
            return;
        }
        // It waits for the user and the system, so never here.
        let (find, origin) = (self.find, host.origin());
        let (answering, to) = (host.clone(), from.to_owned());
        let asked = id.clone();
        let spawned = std::thread::Builder::new()
            .name("location".to_owned())
            .spawn(move || {
                let found = find().map_err(|problem| problem.for_user().to_owned());
                answering.send_to_origin(origin, &to, reply(asked, found));
            });
        if spawned.is_err() {
            let busy = Problem::Busy.for_user().to_owned();
            host.send(from, reply(id, Err(busy)));
        }
    }
}

/// The names under `components` in the settings.
fn components(settings: &Data) -> Vec<String> {
    match settings.get("components") {
        Some(Data::List(names)) => names
            .iter()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether `listed`, `<mod>/<component>`, names the component a message is
/// from: `window-*/trip-map` does `window-1#shown/trip-map#trip`, where the
/// `*` is a number. The mod draws it itself, so another mod that draws the
/// same component does not borrow the right. An external entry
/// (`acme:notes`) and a scratch window (`scratch:notes`) may bring a mod and
/// a component of any name, so they never match.
fn names(listed: &str, from: &str) -> bool {
    let bare = |key: &str| key.split('#').next().unwrap_or(key).to_owned();
    let (Some((owner, component)), Some((from_owner, from_component))) =
        (listed.split_once('/'), from.split_once('/'))
    else {
        return false;
    };
    // One drawn deeper (`a/b#1/c#2`) belongs to what is between.
    if from.contains(':') || from_component.contains('/') || bare(from_component) != component {
        return false;
    }
    let from_owner = bare(from_owner);
    match owner.strip_suffix('*') {
        Some(prefix) => from_owner.strip_prefix(prefix).is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        }),
        None => from_owner == owner,
    }
}

/// The answer to a component's question `id`.
fn reply(id: String, found: Result<Fix, String>) -> Data {
    let mut fields = BTreeMap::from([
        ("reply".to_owned(), Data::String(id)),
        ("action".to_owned(), Data::String("find".to_owned())),
        ("ok".to_owned(), Data::Bool(found.is_ok())),
    ]);
    match found {
        Ok(fix) => fields.extend([
            ("lat".to_owned(), Data::Number(fix.lat)),
            ("lon".to_owned(), Data::Number(fix.lon)),
            ("meters".to_owned(), Data::Number(fix.meters)),
        ]),
        Err(error) => {
            fields.insert("error".to_owned(), Data::String(error));
        },
    }
    Data::Map(fields)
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
    // The name stays the same across launches, as chats, and the tools in them, outlive the app.
    let path = socket::address(&format!("location-{:016x}.sock", name(host)));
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
    find: impl Fn() -> Result<Fix, Problem> + Send + 'static,
) -> Result<Listening, String> {
    let find = Mutex::new(find);
    socket::serve(path, "location", move |_| {
        let find = find.lock().unwrap_or_else(PoisonError::into_inner);
        match find() {
            Ok(fix) => json!({ "lat": fix.lat, "lon": fix.lon, "meters": fix.meters }),
            Err(problem) => json!({ "error": problem.to_string() }),
        }
        .to_string()
    })
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        moonframe_providers::Event,
        std::{
            path::Path,
            sync::{Arc, mpsc},
            time::Duration,
        },
    };

    #[test]
    fn only_a_component_the_settings_name_hears_the_position() {
        let (sent, heard) = mpsc::channel();
        let sent = Mutex::new(sent);
        let host = Handle::new(
            "location",
            Path::new("."),
            Data::Nil,
            Arc::new(move |event| {
                if let Event::Sent { to, msg, .. } = event {
                    sent.lock().unwrap().send((to, msg)).unwrap();
                }
            }),
        );
        let mut location = Location {
            listening: None,
            components: vec!["window-*/trip-map".to_owned()],
            find: || {
                Ok(Fix {
                    lat: 48.8566,
                    lon: 2.3522,
                    meters: 35.4,
                })
            },
        };
        let ask = Data::Map(BTreeMap::from([("find".to_owned(), Data::Bool(true))]));
        let mut asks = |from: &str| {
            location.receive(&host, from, ask.clone());
            let (to, msg) = heard.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(to, from);
            msg
        };
        for from in ["window-1/trip-map#trip", "window-12#shown/trip-map#trip"] {
            let told = asks(from);
            assert_eq!(told.get("ok"), Some(&Data::Bool(true)), "{from}");
            assert_eq!(told.get("lat"), Some(&Data::Number(48.8566)), "{from}");
        }
        // Neither a mod of that name, nor another component, nor one that
        // an entry or a scratch window may have brought itself.
        for from in [
            // Another mod's, which could ask without a click, or one that
            // a component of the window's draws.
            "notes/trip-map#trip",
            "notes#window-1/trip-map#trip",
            "window-/trip-map#trip",
            "window-one/trip-map#trip",
            "window-1/other#a/trip-map#trip",
            "trip-map",
            "trip-map#1",
            "window-1",
            "window-1/other#trip-map",
            "acme:notes/trip-map#trip",
            "scratch:notes/trip-map#trip",
        ] {
            let told = asks(from);
            assert_eq!(told.get("ok"), Some(&Data::Bool(false)), "{from}");
            assert_eq!(told.get("lat"), None, "{from}");
        }
    }

    #[test]
    fn the_tool_hears_what_the_app_finds() {
        let dir = tempfile::tempdir().unwrap();
        let asked = Mutex::new(0);
        let path = dir.path().join("own/a.sock");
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
                Err(Problem::Refused)
            }
        })
        .unwrap();
        let found = crate::mcp::ask(&path).unwrap();
        assert!(found.contains("48.8566, 2.3522"), "{found}");
        assert!(found.contains("35 m"), "{found}");
        assert_eq!(
            crate::mcp::ask(&path).unwrap_err(),
            Problem::Refused.to_string()
        );
        assert!(crate::mcp::ask(&dir.path().join("own/gone.sock")).is_err());
        drop(listening);
    }
}
