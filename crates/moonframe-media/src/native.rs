//! The `media` provider: starts the engine (crates/moonframe-media/engine,
//! a program of its own, so a decoder that crashes never takes the window
//! with it) and relays. A mod's message goes to the engine as a
//! `{"from": MOD, "message": ...}` line; the engine's `{"publish": STATE}`
//! lines become `app.media`, and its `{"send": {"to": MOD, "msg": ...}}`
//! lines go to that mod.
//!
//! Only mods listed in `[settings] askers` may ask anything: the engine
//! reads the files they name and writes the movies they export, so a mod
//! the app doesn't list is refused, as the `words` provider refuses one.
//! The components in `[settings] components` (`window-*/clip-editor`) may
//! only play a clip or a small cut, look at it, and save it as a new movie
//! among the user's ([`WATCHES`], `saved.rs`). They open the app's own files,
//! the movies saved here and what the user gave their window or the chat (`reach.rs`); for
//! any other, the answer is `{ media = { ask = PATHS } }`: the user has to
//! pick them. The engine is told which file each path led to, as `real`, and
//! opens no other for that message. Only what a component opened itself is saved for it.
//!
//! With `[settings] wait = true` the engine starts at the first message
//! rather than with the app, for one that seldom plays anything.
//! A reply goes back to the window that asked: the relay tags a request
//! with a token and the engine's answer carries it back.
//!
//! An engine that ends is started again on the next message or tick,
//! waiting longer after each failure until one stays up a minute, and is
//! handed the last document opened (none after a `close`). Other messages
//! sent while there is none are dropped. Built from source in a checkout,
//! the first start compiles it, which takes a while: meanwhile
//! `app.media.state` is `"building"`.
//!
//! Without the FFmpeg it needs, the state is `"missing"` with the command
//! that installs it, and nothing is tried until a mod says `"again"`. A
//! picture asked for meanwhile comes once there is an engine.

mod ffmpeg;
mod locate;
mod reach;
mod saved;

use {
    moonframe_core::Data,
    moonframe_providers::{
        Components, Handle, Mods, Native, Origin, from_json, lines, owner, to_json,
    },
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        io::Write,
        process::{Child, ChildStdin, Command, Stdio},
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::{Duration, Instant},
    },
};

/// Where the engine keeps the pictures it makes of a file.
const CACHE: &str = "MOONFRAME_MEDIA_CACHE";
/// The longest line the engine may print: what a provider publishes is
/// capped at 1 MiB.
const MAX_LINE: usize = 2 << 20;
/// How long the engine has to leave once its input closes.
const LEAVE: Duration = Duration::from_secs(2);
/// How long to wait for the errors of an engine that ended.
const LAST_WORDS: Duration = Duration::from_millis(300);
/// The first wait before starting a failed engine again; each doubles.
const QUICKEST: Duration = Duration::from_millis(500);
const SLOWEST: Duration = Duration::from_secs(30);
/// An engine up this long has settled: the next failure waits the least.
const SETTLED: Duration = Duration::from_secs(60);

/// Requests for a still kept while the engine builds or starts again: as
/// many as replies are told apart ([`Relay::origins`]), and more than a cut
/// has shots, whose lengths come with them.
const MOST_WAITING: usize = 256;
/// What a listed component may ask: to play a clip or a small cut, look at
/// it, and save it as a new movie in a folder of the provider's choosing.
/// Never to say where a movie goes, nor to open a document.
const WATCHES: &[&str] = &[
    // keep-sorted start
    "again", "clip", "close", "cut", "loop", "pause", "peaks", "play", "probe", "rate", "save",
    "scrub", "seek", "show", "step", "still", "toggle", "volume",
    "watching",
    // keep-sorted end
];

/// The window each request awaiting a reply came from, by its token.
type Origins = Arc<Mutex<HashMap<u64, Origin>>>;

/// The `media` provider, for `kind = "native"` in a provider.toml.
pub fn native() -> Box<dyn Native> {
    Box::new(Relay::default())
}

#[derive(Default)]
struct Relay {
    engine: Option<Engine>,
    /// A build from source under way, done when its flag is.
    building: Option<(
        thread::JoinHandle<Result<std::path::PathBuf, locate::Trouble>>,
        Arc<AtomicBool>,
    )>,
    /// When to try starting again after a failure.
    retry: Option<Instant>,
    /// The wait after the last failure; doubles while failures come
    /// quicker than `SETTLED`.
    wait: Duration,
    /// When the running engine started.
    started: Option<Instant>,
    /// The mods that may ask.
    askers: Mods,
    /// The components that may play a clip.
    components: Components,
    /// Whose files, given by the user, those may play as well as their own.
    givers: Components,
    /// Nothing starts before the first message.
    asleep: bool,
    /// FFmpeg isn't installed: nothing starts before `"again"`.
    missing: bool,
    /// Stills asked for before the engine first spoke, as their lines: one
    /// that never does left them unread.
    waiting: Vec<String>,
    origins: Origins,
    token: u64,
    /// The last document opened, as its line: the engine's state rather
    /// than a command, so an engine that starts (after a build, or again
    /// after a crash) is handed it.
    document: Option<String>,
    /// Who opened that document, in which window: a component saves its own,
    /// never what another has open.
    opened: Option<(Origin, String)>,
    /// The movies saved for components, which `"show"` shows.
    saved: saved::Saved,
}

struct Engine {
    child: Child,
    input: Option<ChildStdin>,
    /// It said something: it runs.
    spoke: Arc<AtomicBool>,
    /// Reads its errors, and ends with the FFmpeg it did not find.
    errors: Option<thread::JoinHandle<Option<String>>>,
}

impl Engine {
    /// The formula of the FFmpeg an engine that ended did not find.
    fn lacked(&mut self) -> Option<String> {
        if self.spoke.load(Ordering::Acquire) {
            return None;
        }
        let errors = self.errors.take()?;
        let until = Instant::now() + LAST_WORDS;
        while !errors.is_finished() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        if !errors.is_finished() {
            return None;
        }
        errors.join().ok().flatten()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Its cue to leave: input closed.
        self.input = None;
        let until = Instant::now() + LEAVE;
        while Instant::now() < until {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Relay {
    /// Starts the engine unless it runs, is being built or failed a moment
    /// ago.
    fn ensure(&mut self, host: &Handle) {
        if self.missing {
            return;
        }
        if let Some(engine) = &mut self.engine
            && matches!(engine.child.try_wait(), Ok(None))
        {
            if engine.spoke.load(Ordering::Acquire) {
                self.waiting.clear();
            }
            return;
        }
        if self.engine.is_some() {
            self.ended(host);
        }
        if self.missing {
            return;
        }
        if self.retry.is_some_and(|at| Instant::now() < at) {
            return;
        }
        if let Some((_, done)) = &self.building {
            if !done.load(Ordering::Acquire) {
                return;
            }
            let Some((thread, _)) = self.building.take() else {
                return;
            };
            match thread.join() {
                Ok(Ok(path)) => self.spawn(host, &path),
                Ok(Err(locate::Trouble::Missing(install))) => self.lacks(host, &install),
                Ok(Err(locate::Trouble::Other(error))) => self.failed(host, error),
                Err(_) => self.failed(host, "building the media engine panicked".into()),
            }
            return;
        }
        match locate::find() {
            Ok(locate::Found::Ready(path)) => self.spawn(host, &path),
            Ok(locate::Found::Source(source)) => {
                host.publish_json(&json!({ "ready": false, "state": "building" }));
                let done = Arc::new(AtomicBool::new(false));
                let finished = done.clone();
                let thread = thread::spawn(move || {
                    let built = locate::build(&source);
                    finished.store(true, Ordering::Release);
                    built
                });
                self.building = Some((thread, done));
            },
            Err(error) => self.failed(host, error),
        }
    }

    fn spawn(&mut self, host: &Handle, path: &std::path::Path) {
        let mut command = Command::new(path);
        // A group of its own: stopping it reaches all it started.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        // What it makes is for `ui.image`, which shows files from here and
        // the app's own folders only.
        if std::env::var_os(CACHE).is_none() {
            command.env(CACHE, moonframe_packages::paths::images().join("media"));
        }
        let spawned = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                return self.failed(host, format!("cannot start {}: {error}", path.display()));
            },
        };
        let spoke = Arc::new(AtomicBool::new(false));
        if let Some(output) = child.stdout.take() {
            let (host, origins, spoke) = (host.clone(), self.origins.clone(), spoke.clone());
            thread::spawn(move || {
                lines::bounded_lines(output, MAX_LINE, |line| {
                    spoke.store(true, Ordering::Release);
                    relay(&host, &origins, &line);
                })
            });
        }
        let errors = child.stderr.take().map(|errors| {
            thread::spawn(move || {
                let mut lacked = None;
                lines::log_lines(errors, |line| {
                    tracing::info!(provider = "media", "{line}");
                    lacked = lacked.take().or_else(|| ffmpeg::unloaded(&line));
                });
                lacked
            })
        });
        self.retry = None;
        self.started = Some(Instant::now());
        let mut input = child.stdin.take();
        if let (Some(input), Some(line)) = (input.as_mut(), &self.document) {
            let _ = writeln!(input, "{line}").and_then(|()| input.flush());
        }
        if let Some(input) = input.as_mut() {
            for line in &self.waiting {
                let _ = writeln!(input, "{line}").and_then(|()| input.flush());
            }
        }
        self.engine = Some(Engine {
            child,
            input,
            spoke,
            errors,
        });
    }

    /// Whether `from`, in that window, opened what is open.
    fn opened_by(&self, origin: Origin, from: &str) -> bool {
        self.opened
            .as_ref()
            .is_some_and(|(window, by)| *window == origin && by == from)
    }

    /// The engine ended: it lacks its FFmpeg, or went wrong.
    fn ended(&mut self, host: &Handle) {
        let lacked = self.engine.take().and_then(|mut engine| engine.lacked());
        match lacked {
            Some(formula) => self.lacks(host, &ffmpeg::to_run(&formula)),
            None => self.failed(host, "the media engine stopped".into()),
        }
    }

    /// Tells what to install, and waits for `"again"`.
    fn lacks(&mut self, host: &Handle, install: &ffmpeg::Install) {
        self.missing = true;
        moonframe_providers::offers::offer(install.command());
        host.publish_json(&install.state());
    }

    /// Says what went wrong as `app.media`, and waits before trying again.
    fn failed(&mut self, host: &Handle, error: String) {
        tracing::warn!(provider = "media", "{error}");
        host.publish_json(&json!({ "ready": false, "state": "failed", "error": error }));
        let settled = self
            .started
            .take()
            .is_some_and(|at| at.elapsed() >= SETTLED);
        self.wait = if settled || self.wait.is_zero() {
            QUICKEST
        } else {
            (self.wait * 2).min(SLOWEST)
        };
        self.retry = Some(Instant::now() + self.wait);
    }
}

/// Whether all that `message` asks is in [`WATCHES`].
fn watches(message: &Value) -> bool {
    match message {
        Value::String(word) => WATCHES.contains(&word.as_str()),
        // The rest of a map says how: the first of these the engine finds
        // is what it does, so none of its others may be there.
        Value::Object(fields) => {
            !fields.is_empty() && fields.keys().all(|key| WATCHES.contains(&key.as_str()))
        },
        _ => false,
    }
}

/// One line of the engine's: its state, or a message to a mod, which goes
/// to the window that asked when it carries a request's token.
fn relay(host: &Handle, origins: &Origins, line: &str) {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        tracing::warn!(provider = "media", "not JSON from the engine: {line}");
        return;
    };
    if let Some(state) = value.get("publish") {
        host.publish_json(state);
    } else if let Some(send) = value.get("send") {
        let to = send.get("to").and_then(Value::as_str).unwrap_or_default();
        let token = send.get("token").and_then(Value::as_u64);
        let origin = token.and_then(|token| {
            origins
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&token)
        });
        // A reply to one window whose request was forgotten goes nowhere,
        // never to every window.
        if token.is_some() && origin.is_none() {
            tracing::warn!(
                provider = "media",
                "a reply whose window was forgotten, dropped"
            );
            return;
        }
        match send.get("msg").map(from_json) {
            Some(Ok(msg)) if !to.is_empty() => match origin {
                Some(origin) => host.send_to_origin(origin, to, msg),
                None => host.send(to, msg),
            },
            Some(Err(error)) => {
                tracing::warn!(provider = "media", "a reply too large to send: {error}")
            },
            _ => {},
        }
    }
}

impl Native for Relay {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let settings = host.settings();
        self.askers = Mods::from_settings(settings, "askers");
        self.components = Components::from_settings(settings, "components");
        self.givers = Components::from_settings(settings, "givers");
        self.asleep = settings.get("wait") == Some(&Data::Bool(true));
        if self.asleep {
            host.publish_json(&json!({ "ready": false, "state": "waiting" }));
            return Ok(());
        }
        self.ensure(host);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        if self.asleep {
            return;
        }
        self.ensure(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        let trusted = self.askers.allows(from);
        let refused = if trusted {
            None
        } else if !self.components.allows(from) {
            Some(format!(
                "`{}` isn't in the media provider's askers",
                owner(from)
            ))
        } else if !watches(&message) {
            Some("a component may only play and save a clip".to_owned())
        } else {
            None
        };
        if let Some(refused) = refused {
            tracing::warn!(provider = "media", "{refused}");
            if let Ok(reply) = from_json(&json!({ "media": { "error": refused } })) {
                host.send(from, reply);
            }
            return;
        }
        let folder = host.settings().get("folder").and_then(Data::as_str);
        let mut real = None;
        if !trusted {
            let vetted = reach::vetted(
                &message,
                &reach::folders(saved::movies(folder)),
                &reach::Who {
                    from,
                    givers: &self.givers,
                },
            );
            match vetted {
                Ok(files) => real = Some(files),
                Err(ask) => {
                    tracing::warn!(
                        provider = "media",
                        "`{from}` names files the user did not give"
                    );
                    if let Ok(reply) = from_json(&json!({ "media": { "ask": ask } })) {
                        host.send_to_origin(host.origin(), from, reply);
                    }
                    return;
                },
            }
        }
        self.asleep = false;
        if message == json!("again") {
            // The user installed something: look now, not after the wait.
            (self.missing, self.retry) = (false, None);
            self.ensure(host);
            return;
        }
        if message == json!("show") {
            if let Some(path) = self.saved.last(host.origin(), from) {
                saved::show(path);
            }
            return;
        }
        if !trusted
            && !self.opened_by(host.origin(), from)
            && message
                .get("save")
                .is_some_and(|save| *save != json!(false))
        {
            let error = "another video is open: play this one, then save it";
            if let Ok(reply) = from_json(&json!({ "media": { "error": error } })) {
                host.send_to_origin(host.origin(), from, reply);
            }
            return;
        }
        let message = match message.get("save") {
            None => message,
            Some(Value::Bool(false)) => json!({ "export": false }),
            Some(asked) => {
                let name = asked["name"].as_str().unwrap_or_default();
                match saved::path(folder, name) {
                    Ok(path) => {
                        self.saved.add(host.origin(), from, path.clone());
                        json!({ "export": { "path": path, "fresh": true, "id": asked["id"] } })
                    },
                    Err(error) => {
                        if let Ok(reply) = from_json(&json!({ "media": { "error": error } })) {
                            host.send_to_origin(host.origin(), from, reply);
                        }
                        return;
                    },
                }
            },
        };
        let mut line = json!({ "from": from, "message": message });
        if let Some(real) = real.filter(|files| !files.is_empty()) {
            line["real"] = json!(real);
        }
        let still = message.get("still").is_some();
        if still || message.get("peaks").is_some() {
            // Its reply goes back to this window only.
            self.token += 1;
            let mut origins = self.origins.lock().unwrap_or_else(PoisonError::into_inner);
            // A reply that never came is forgotten, not kept forever: the
            // oldest go, the latest stay.
            let oldest = self.token.saturating_sub(MOST_WAITING as u64);
            origins.retain(|token, _| *token > oldest);
            origins.insert(self.token, host.origin());
            line["token"] = json!(self.token);
        }
        let line = line.to_string();
        if message.get("open").is_some()
            || message.get("clip").is_some()
            || message.get("cut").is_some()
        {
            self.document = Some(line.clone());
            self.opened = Some((host.origin(), from.to_owned()));
        } else if message == json!("close") || message.get("close").is_some() {
            self.document = None;
            self.opened = None;
        }
        self.ensure(host);
        // A picture is as good later. Like any link that is down, any other
        // message is dropped rather than played at some later moment.
        let spoke = self
            .engine
            .as_ref()
            .is_some_and(|engine| engine.spoke.load(Ordering::Acquire));
        if still && !spoke && self.waiting.len() < MOST_WAITING {
            self.waiting.push(line.clone());
        }
        let Some(input) = self
            .engine
            .as_mut()
            .and_then(|engine| engine.input.as_mut())
        else {
            tracing::debug!(provider = "media", "no engine yet: a message dropped");
            return;
        };
        if writeln!(input, "{line}")
            .and_then(|()| input.flush())
            .is_err()
        {
            self.ended(host);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, unsafe_code)]
mod tests;
