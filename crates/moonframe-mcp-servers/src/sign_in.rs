//! Signing in to a server in the user's browser. Each runs on a thread of its
//! own, as it waits on the network and then on the user.
//!
//! Where the browser is sent is told to no one but the browser: `app.mcp` is
//! read by every mod, and what its address holds would let one finish the
//! sign-in with an account that is not the user's.

use {
    crate::own::told,
    herdr_mcp::gateway::{Config, Record},
    std::{
        collections::BTreeMap,
        hash::{BuildHasher as _, RandomState},
        process::{Command, Stdio},
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::{Duration, Instant},
    },
};

/// How one stands, by the exact record key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Failed(String),
    Waiting(String),
}

type Open = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

struct Attempt {
    key: String,
    stage: Stage,
    cancelled: Arc<AtomicBool>,
}

#[derive(Clone)]
pub(crate) struct SignIns {
    attempts: Arc<Mutex<BTreeMap<String, Attempt>>>,
    /// Held by the one that listens: an app of the user's own has one fixed
    /// address to come back to.
    turn: Arc<Mutex<()>>,
    open: Open,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SignIns {
    pub(crate) fn new(open: Open) -> Self {
        Self {
            attempts: Arc::default(),
            turn: Arc::default(),
            open,
        }
    }

    pub(crate) fn stages(&self) -> BTreeMap<String, Stage> {
        lock(&self.attempts)
            .values()
            .map(|attempt| (attempt.key.clone(), attempt.stage.clone()))
            .collect()
    }

    /// Ends the one for `name`, and forgets why the last did not work.
    pub(crate) fn cancel(&self, name: &str) {
        if let Some(attempt) = lock(&self.attempts).remove(name) {
            attempt.cancelled.store(true, Ordering::Release);
        }
    }

    pub(crate) fn cancel_attempt(&self, name: &str, binding: Option<&str>) -> Result<(), String> {
        let mut attempts = lock(&self.attempts);
        let Some(attempt) = attempts.get(name) else {
            return Err("That sign-in already ended.".into());
        };
        if !matches!(&attempt.stage, Stage::Waiting(id) if Some(id.as_str()) == binding) {
            return Err("This sign-in changed. Check it again.".into());
        }
        attempt.cancelled.store(true, Ordering::Release);
        attempts.remove(name);
        Ok(())
    }

    /// Ends every one, as the provider stops: the next could neither show nor
    /// cancel it, and it would keep the address the user's own app comes back to.
    pub(crate) fn stop(&self) {
        for attempt in std::mem::take(&mut *lock(&self.attempts)).into_values() {
            attempt.cancelled.store(true, Ordering::Release);
        }
    }

    /// Opens the browser to sign in to `record`, in place of any other that
    /// waits. `done` is called once it is over, however it went.
    pub(crate) fn start(
        &self,
        config: Config,
        record: Record,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let name = record.server.name.clone();
        let key = record.key().map_err(|error| told(&error))?;
        let attempt_id = format!("{:016x}", RandomState::new().hash_one(&key));
        {
            let mut attempts = lock(&self.attempts);
            attempts.retain(|_, attempt| {
                let waits = matches!(attempt.stage, Stage::Waiting(_));
                if waits {
                    attempt.cancelled.store(true, Ordering::Release);
                }
                !waits
            });
            attempts.insert(name.clone(), Attempt {
                key,
                stage: Stage::Waiting(attempt_id),
                cancelled: Arc::clone(&cancelled),
            });
        }
        let signs = self.clone();
        let spawned = thread::Builder::new()
            .name("mcp-sign-in".to_owned())
            .spawn(move || {
                let result = signs.run(&config, &record, &cancelled);
                signs.settle(&record.server.name, &cancelled, result);
                done();
            });
        if let Err(error) = spawned {
            self.cancel(&name);
            return Err(format!("can't start signing in: {error}"));
        }
        Ok(())
    }

    fn run(&self, config: &Config, record: &Record, cancelled: &AtomicBool) -> Result<(), String> {
        let _turn = lock(&self.turn);
        let over = || cancelled.load(Ordering::Acquire);
        if over() {
            return Ok(());
        }
        let pending = config.start_sign_in(record).map_err(|error| told(&error))?;
        if over() {
            return Ok(());
        }
        (self.open)(pending.authorize_url())?;
        config
            .finish_sign_in(record, pending, over)
            .map_err(|error| told(&error))
    }

    /// Keeps how it ended, unless another took its place.
    fn settle(&self, name: &str, cancelled: &AtomicBool, result: Result<(), String>) {
        let mut attempts = lock(&self.attempts);
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        match result {
            Ok(()) => {
                attempts.remove(name);
            },
            Err(why) => {
                tracing::info!("mcp: signing in to {name}: {why}");
                if let Some(attempt) = attempts.get_mut(name) {
                    attempt.stage = Stage::Failed(why);
                }
            },
        }
    }
}

/// How long an opener has to say that it could not. One may stay as long as the
/// browser it started, as `xdg-open` can.
const OPENS: Duration = Duration::from_secs(3);

/// Opens `url` in the user's browser.
pub(crate) fn browser(url: &str) -> Result<(), String> {
    // The server said it: nothing else may be opened by it.
    let page = url.starts_with("https://") || url.starts_with("http://");
    if !page || url.contains(|c: char| c.is_control() || c.is_whitespace() || c == '"') {
        return Err("the server gave no web page to sign in on".to_owned());
    }
    let mut command = if cfg!(target_os = "macos") {
        Command::new("/usr/bin/open")
    } else if cfg!(windows) {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        Command::new("xdg-open")
    };
    command.arg(url);
    open(command, OPENS)
}

/// Runs `command`, and waits `patience` for it to fail.
pub(crate) fn open(mut command: Command, patience: Duration) -> Result<(), String> {
    let failed = || "can't open your browser".to_owned();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| failed())?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) | Err(_) => return Err(failed()),
            Ok(None) if started.elapsed() < patience => thread::sleep(Duration::from_millis(20)),
            Ok(None) => break,
        }
    }
    // Only to have its end noticed; without the thread it is noticed later.
    let _ = thread::Builder::new()
        .name("mcp-browser".to_owned())
        .spawn(move || child.wait());
    Ok(())
}
