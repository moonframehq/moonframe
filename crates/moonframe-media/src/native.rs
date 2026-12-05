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
//! A reply goes back to the window that asked: the relay tags a request
//! with a token and the engine's answer carries it back.
//!
//! An engine that ends is started again on the next message or tick,
//! waiting longer after each failure until one stays up a minute, and is
//! handed the last document opened (none after a `close`). Other messages
//! sent while there is none are dropped. Built from source in a checkout,
//! the first start compiles it, which takes a while: meanwhile
//! `app.media.state` is `"building"`.

mod locate;

use {
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, Origin, from_json, lines, owner, to_json},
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

/// The longest line the engine may print: what a provider publishes is
/// capped at 1 MiB.
const MAX_LINE: usize = 2 << 20;
/// How long the engine has to leave once its input closes.
const LEAVE: Duration = Duration::from_secs(2);
/// The first wait before starting a failed engine again; each doubles.
const QUICKEST: Duration = Duration::from_millis(500);
const SLOWEST: Duration = Duration::from_secs(30);
/// An engine up this long has settled: the next failure waits the least.
const SETTLED: Duration = Duration::from_secs(60);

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
        thread::JoinHandle<Result<std::path::PathBuf, String>>,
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
    origins: Origins,
    token: u64,
    /// The last document opened, as its line: the engine's state rather
    /// than a command, so an engine that starts (after a build, or again
    /// after a crash) is handed it.
    document: Option<String>,
}

struct Engine {
    child: Child,
    input: Option<ChildStdin>,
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
        if self
            .engine
            .as_mut()
            .is_some_and(|engine| matches!(engine.child.try_wait(), Ok(None)))
        {
            return;
        }
        if self.engine.take().is_some() {
            self.failed(host, "the media engine stopped".into());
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
                Ok(Err(error)) => self.failed(host, error),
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
        if let Some(output) = child.stdout.take() {
            let (host, origins) = (host.clone(), self.origins.clone());
            thread::spawn(move || {
                lines::bounded_lines(output, MAX_LINE, |line| relay(&host, &origins, &line))
            });
        }
        if let Some(errors) = child.stderr.take() {
            thread::spawn(move || {
                lines::log_lines(errors, |line| tracing::info!(provider = "media", "{line}"))
            });
        }
        self.retry = None;
        self.started = Some(Instant::now());
        let mut input = child.stdin.take();
        if let (Some(input), Some(line)) = (input.as_mut(), &self.document) {
            let _ = writeln!(input, "{line}").and_then(|()| input.flush());
        }
        self.engine = Some(Engine { input, child });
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
        self.askers = Mods::from_settings(host.settings(), "askers");
        self.ensure(host);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        self.ensure(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if !self.askers.allows(from) {
            let refused = format!("`{}` isn't in the media provider's askers", owner(from));
            tracing::warn!(provider = "media", "{refused}");
            if let Ok(reply) = from_json(&json!({ "media": { "error": refused } })) {
                host.send(from, reply);
            }
            return;
        }
        let message = to_json(&message);
        let mut line = json!({ "from": from, "message": message });
        if message.get("peaks").is_some() {
            // Its reply goes back to this window only.
            self.token += 1;
            let mut origins = self.origins.lock().unwrap_or_else(PoisonError::into_inner);
            // A reply that never came is forgotten, not kept forever: the
            // oldest go, the latest 256 stay.
            let oldest = self.token.saturating_sub(256);
            origins.retain(|token, _| *token > oldest);
            origins.insert(self.token, host.origin());
            line["token"] = json!(self.token);
        }
        let line = line.to_string();
        if message.get("open").is_some() {
            self.document = Some(line.clone());
        } else if message == json!("close") || message.get("close").is_some() {
            self.document = None;
        }
        self.ensure(host);
        let Some(input) = self
            .engine
            .as_mut()
            .and_then(|engine| engine.input.as_mut())
        else {
            // Like any link that is down, the message is dropped rather
            // than played at some later moment.
            tracing::debug!(provider = "media", "no engine yet: a message dropped");
            return;
        };
        if writeln!(input, "{line}")
            .and_then(|()| input.flush())
            .is_err()
        {
            self.engine = None;
            self.failed(host, "the media engine stopped".into());
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, unsafe_code)]
mod tests;
