//! The account: signing in and out, and the thread that keeps its mail.

use {
    crate::{
        access::Asking,
        kept::{Keep, Record, SignIn},
        mirror::{Error, Mirror},
        server::Server,
    },
    chrono::{DateTime, Local},
    moonframe_core::Data,
    moonframe_providers::{Handle, Origin},
    moonmail_network::{SecretString, validate_address},
    serde_json::{Value, json},
    std::{
        fs::{self, File, TryLockError},
        path::PathBuf,
        sync::{
            Arc, Condvar, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
        thread,
        time::{Duration, Instant},
    },
};

/// How often new mail is looked for.
const EVERY: Duration = Duration::from_secs(5 * 60);
/// The first and the longest wait after a failure.
const RETRY: Duration = Duration::from_secs(30);
const RETRY_MOST: Duration = Duration::from_secs(30 * 60);
/// How often another copy of the app that keeps the mail is looked for.
const BUSY: Duration = Duration::from_secs(15);
/// The same, to delete the mail.
const AGAIN: Duration = Duration::from_secs(1);
const CANCELLED: &str = "the sign-in was cancelled";

type Ask = Box<dyn Fn(&Arc<AtomicBool>) -> Result<bool, String> + Send + Sync>;
type Tell = Box<dyn Fn() + Send + Sync>;

/// What the app does for it.
pub(crate) struct App {
    /// Asks the user, unless that was settled before they see it.
    pub ask: Ask,
    pub withdraw: Tell,
    /// What Settings shows is not what it was.
    pub changed: Tell,
}

/// Who waits for a sign-in.
pub(crate) struct Asker {
    pub to: String,
    pub origin: Origin,
}

#[derive(Default)]
pub(crate) struct Inner {
    pub record: Record,
    pub asking: Asking,
    /// Whether the record was read, or why it could not be.
    loaded: Option<Result<(), String>>,
    trying: Option<(u64, Asker)>,
    /// Why the last sign-in did not work.
    sign_in_error: Option<String>,
    /// Gmail no longer takes the password.
    expired: bool,
    pub mail: Mail,
    /// When to sync next; at once when there is none.
    due: Option<Instant>,
    failures: u32,
    /// The user signed out: the mail here goes.
    forget: bool,
    published: Option<Value>,
}

impl Inner {
    /// Why the record could not be read, when it could not: what is changed
    /// would be saved over it.
    pub fn readable(&self) -> Result<(), String> {
        self.loaded.clone().unwrap_or(Ok(()))
    }
}

/// How the mail here stands.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mail {
    pub total: u64,
    pub bytes: u64,
    pub syncing: bool,
    pub checked: Option<DateTime<Local>>,
    pub problem: Option<String>,
}

pub(crate) struct Gmail {
    host: Handle,
    server: Server,
    keep: Box<dyn Keep>,
    pub mirror: Mirror,
    /// Held while mail is downloaded, by one process.
    lock_file: PathBuf,
    pub app: App,
    state: Mutex<Inner>,
    wake: Condvar,
    /// One change to the record at a time: saving it may wait on the
    /// Keychain, and so on the user, with `state` free.
    changes: Mutex<()>,
    /// One question to the user at a time.
    pub asks: Mutex<()>,
    /// Another account, or none, from here on.
    epoch: AtomicU64,
    attempts: AtomicU64,
    quit: AtomicBool,
}

impl Gmail {
    /// `root` is the folder of the mail, its own.
    pub fn new(host: Handle, server: Server, keep: Box<dyn Keep>, root: PathBuf, app: App) -> Self {
        Self {
            host,
            server,
            keep,
            lock_file: root.with_extension("lock"),
            mirror: Mirror::new(root),
            app,
            state: Mutex::default(),
            wake: Condvar::new(),
            changes: Mutex::new(()),
            asks: Mutex::new(()),
            epoch: AtomicU64::new(0),
            attempts: AtomicU64::new(0),
            quit: AtomicBool::new(false),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    /// Ends the thread at the next message, and takes back what is asked.
    pub fn quit(&self) {
        self.quit.store(true, Ordering::SeqCst);
        let mut state = self.lock();
        state.asking.settle();
        state.trying = None;
        drop(state);
        self.wake.notify_all();
        (self.app.withdraw)();
    }

    // The record ------------------------------------------------------------

    /// Changes the record and saves it. Not saved, it is as it was.
    ///
    /// One change ends before the next begins, so `change` can tell whether
    /// what led to it still holds, and give up with an error. `then` comes in
    /// one step with the new record: nothing sees the one without the other.
    pub fn change(
        &self,
        change: impl FnOnce(&mut Inner, &mut Record) -> Result<(), String>,
        then: impl FnOnce(&mut Inner),
    ) -> Result<(), String> {
        let _one = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
        self.load();
        let record = {
            let mut state = self.lock();
            let mut record = state.record.clone();
            change(&mut state, &mut record)?;
            record
        };
        record.save(&*self.keep)?;
        let mut state = self.lock();
        state.record = record;
        then(&mut state);
        Ok(())
    }

    /// Reads the record, once. `changes` is held.
    fn load(&self) {
        if self.lock().loaded.is_some() {
            return;
        }
        let loaded = Record::load(&*self.keep);
        let mut state = self.lock();
        state.loaded = Some(loaded.map(|record| {
            // Signed out, but the app ended before the mail was gone.
            state.forget = record.sign_in.is_none() && self.mirror.exists();
            state.record = record;
        }));
    }

    /// Where the sign-in stands, as the `sign-in` component takes it.
    fn auth(state: &Inner) -> Value {
        let status = if state.loaded.is_none() {
            "checking"
        } else if state.trying.is_some() {
            "verifying"
        } else if state.expired {
            "expired"
        } else if state.record.sign_in.is_some() {
            "signed_in"
        } else {
            "signed_out"
        };
        let mut auth = json!({ "status": status });
        if let Some(sign_in) = &state.record.sign_in {
            auth["login"] = json!(sign_in.email);
        }
        let unread = state
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.as_ref().err());
        if let Some(error) = state.sign_in_error.as_ref().or(unread) {
            auth["error"] = json!(error);
        }
        auth
    }

    /// Publishes the sign-in, if it changed. How far the mail is goes to
    /// Settings alone: published, each message would draw the window again.
    fn publish(&self) {
        {
            let mut state = self.lock();
            let told = json!({ "auth": Self::auth(&state) });
            if state.published.as_ref() != Some(&told) {
                self.host.publish_json(&told);
                state.published = Some(told);
            }
        }
        (self.app.changed)();
    }

    fn reply(&self, asker: &Asker, action: &str, result: &Result<Option<String>, String>) {
        let mut told = vec![
            ("reply", Data::from(action)),
            ("action", action.into()),
            ("ok", result.is_ok().into()),
        ];
        match result {
            Ok(Some(login)) => told.push(("login", login.as_str().into())),
            Ok(None) => {},
            Err(error) => told.push(("error", error.as_str().into())),
        }
        self.host
            .send_to_origin(asker.origin, &asker.to, Data::map(told));
    }

    // Signing in and out ----------------------------------------------------

    /// Tries the app password, and keeps it once Gmail took it.
    pub fn sign_in(self: &Arc<Self>, asker: Asker, email: &str, password: &str) {
        match read_sign_in(email, password) {
            Ok(sign_in) => self.attempt(asker, sign_in),
            Err(error) => self.reply(&asker, "sign_in", &Err(error)),
        }
    }

    pub(crate) fn attempt(self: &Arc<Self>, asker: Asker, sign_in: SignIn) {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut state = self.lock();
            if state.trying.is_some() {
                drop(state);
                let error = "a sign-in is already under way".to_owned();
                self.reply(&asker, "sign_in", &Err(error));
                return;
            }
            state.trying = Some((attempt, asker));
            state.sign_in_error = None;
        }
        self.publish();
        let gmail = Arc::clone(self);
        spawn("gmail-sign-in", move || gmail.verify(attempt, sign_in));
    }

    fn verify(&self, attempt: u64, sign_in: SignIn) {
        let tried = self
            .server
            .account(&sign_in.email)
            .and_then(|account| self.server.connect(&account, &sign_in.secret()))
            .map(drop)
            .map_err(|error| words(&Error::Network(error)));
        let email = sign_in.email.clone();
        let mut asker = None;
        let result = self.change(
            |state, record| {
                // None when it was cancelled, or they signed out, meanwhile.
                asker = state.trying.take_if(|(at, _)| *at == attempt);
                if asker.is_none() {
                    return Err(CANCELLED.to_owned());
                }
                tried?;
                // What was allowed was of another person's mail.
                let same = record
                    .sign_in
                    .as_ref()
                    .is_some_and(|one| one.email == sign_in.email);
                record.allowed &= same;
                record.off &= same;
                record.sign_in = Some(sign_in);
                Ok(())
            },
            |state| {
                self.epoch.fetch_add(1, Ordering::SeqCst);
                state.loaded = Some(Ok(()));
                state.expired = false;
                state.forget = false;
                state.asking.reset();
                state.mail = Mail::default();
                state.failures = 0;
                state.due = None;
            },
        );
        let Some((_, asker)) = asker else {
            return;
        };
        if let Err(error) = &result {
            self.lock().sign_in_error = Some(error.clone());
        }
        (self.app.withdraw)();
        self.wake.notify_all();
        self.reply(&asker, "sign_in", &result.map(|()| Some(email)));
        self.publish();
    }

    pub fn cancel(&self) {
        let trying = self.lock().trying.take();
        self.cancelled(trying);
        self.publish();
    }

    fn cancelled(&self, trying: Option<(u64, Asker)>) {
        if let Some((_, asker)) = trying {
            self.reply(&asker, "sign_in", &Err(CANCELLED.to_owned()));
        }
    }

    /// Forgets the password, who may read, and the mail kept here. The mail
    /// goes on the thread, or at the next launch: see [`Self::load`].
    pub fn sign_out(&self) -> Result<(), String> {
        let mut trying = None;
        let done = self.change(
            |state, record| {
                // A sign-in still being tried would undo it.
                trying = state.trying.take();
                *record = Record::default();
                Ok(())
            },
            |state| {
                self.epoch.fetch_add(1, Ordering::SeqCst);
                state.loaded = Some(Ok(()));
                state.asking.reset();
                state.expired = false;
                state.sign_in_error = None;
                state.mail = Mail::default();
                state.forget = true;
            },
        );
        self.cancelled(trying);
        self.wake.notify_all();
        (self.app.withdraw)();
        self.publish();
        done
    }

    pub fn sign_out_for(self: &Arc<Self>, asker: Asker) {
        let gmail = Arc::clone(self);
        // The Keychain may ask the user.
        spawn("gmail-sign-out", move || {
            let result = gmail.sign_out().map(|()| None);
            gmail.reply(&asker, "sign_out", &result);
        });
    }

    // The thread ------------------------------------------------------------

    pub fn start(self: &Arc<Self>) {
        let gmail = Arc::clone(self);
        spawn("gmail", move || gmail.run());
    }

    fn run(&self) {
        {
            let _one = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
            self.load();
        }
        self.publish();
        while let Some(task) = self.next() {
            match task {
                Task::Forget => self.forget(),
                Task::Sync(epoch, sign_in) => self.pass_over(epoch, &sign_in),
            }
        }
    }

    /// Waits for something to do; nothing once the provider is gone.
    fn next(&self) -> Option<Task> {
        let mut state = self.lock();
        loop {
            if self.quit.load(Ordering::SeqCst) {
                return None;
            }
            let wait = match (&state.record.sign_in, state.due) {
                _ if state.forget => return Some(Task::Forget),
                (Some(sign_in), due) if !state.expired => {
                    let wait = due.map_or(Duration::ZERO, |due| {
                        due.saturating_duration_since(Instant::now())
                    });
                    if wait.is_zero() {
                        return Some(Task::Sync(self.epoch(), sign_in.clone()));
                    }
                    Some(wait)
                },
                _ => None,
            };
            state = match wait {
                Some(wait) => {
                    let waited = self.wake.wait_timeout(state, wait);
                    waited.unwrap_or_else(PoisonError::into_inner).0
                },
                None => self
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    fn forget(&self) {
        // Not under a download that has yet to see that it is cancelled.
        let done = match self.hold() {
            Ok(Some(_held)) => self.mirror.delete(),
            Ok(None) => {
                let state = self.lock();
                if !self.quit.load(Ordering::SeqCst) {
                    drop(self.wake.wait_timeout(state, AGAIN));
                }
                return;
            },
            Err(error) => Err(Error::Io(error)),
        };
        let mut state = self.lock();
        // Tried again at the next launch, which finds the folder.
        state.forget = false;
        if let Err(error) = done {
            tracing::warn!("gmail: the mail kept here is not all deleted: {error}");
            state.sign_in_error = Some(format!(
                "Some of the mail kept here could not be deleted: {error}"
            ));
        }
        drop(state);
        self.publish();
    }

    fn pass_over(&self, epoch: u64, sign_in: &SignIn) {
        let cancelled = || self.quit.load(Ordering::SeqCst) || self.epoch() != epoch;
        // A Mac asleep, another launch or a reload: each finds it as it was.
        let _held = match self.hold() {
            Ok(Some(held)) => held,
            Ok(None) => {
                let mut state = self.lock();
                state.mail.total = self.mirror.total().unwrap_or(0);
                state.due = Some(Instant::now() + BUSY);
                return;
            },
            Err(error) => return self.failed(epoch, &Error::Io(error)),
        };
        let started = Instant::now();
        let at = |change: &dyn Fn(&mut Mail)| {
            let mut state = self.lock();
            if self.epoch() == epoch {
                change(&mut state.mail);
                drop(state);
                (self.app.changed)();
            }
        };
        let mut before = 0;
        let done = self.mirror.open(&sign_in.email).and_then(|()| {
            // None of a folder just made.
            before = self.mirror.total().unwrap_or(0);
            at(&|mail| {
                mail.syncing = true;
                mail.total = before;
            });
            self.mirror.sync(
                &self.server,
                &sign_in.email,
                &sign_in.secret(),
                |total| at(&|mail| mail.total = total),
                cancelled,
            )
        });
        if cancelled() {
            return;
        }
        if let Err(error) = done {
            return self.failed(epoch, &error);
        }
        // Only when there is something new to count: it looks at every file.
        let (total, bytes) = {
            let state = self.lock();
            (state.mail.total, state.mail.bytes)
        };
        let bytes = if total != before || bytes == 0 {
            self.mirror.bytes()
        } else {
            bytes
        };
        tracing::info!(
            messages = total,
            new = total.saturating_sub(before),
            bytes,
            seconds = started.elapsed().as_secs_f64(),
            "gmail: in step"
        );
        let mut state = self.lock();
        if self.epoch() != epoch {
            return;
        }
        state.failures = 0;
        state.due = Some(Instant::now() + EVERY);
        state.mail = Mail {
            total,
            bytes,
            syncing: false,
            checked: Some(Local::now()),
            problem: None,
        };
        drop(state);
        (self.app.changed)();
    }

    fn failed(&self, epoch: u64, error: &Error) {
        let mut state = self.lock();
        if self.epoch() != epoch || error.cancelled() {
            return;
        }
        // Never whose mail it is.
        tracing::warn!("gmail: not in step: {error}");
        state.mail.syncing = false;
        state.expired = error.refused();
        state.mail.problem = (!state.expired).then(|| words(error));
        let wait = RETRY.saturating_mul(1 << state.failures.min(10));
        state.due = Some(Instant::now() + wait.min(RETRY_MOST));
        state.failures = state.failures.saturating_add(1);
        drop(state);
        self.publish();
    }

    /// The file that says this process downloads, or nothing while another
    /// does. It is let go as it is dropped.
    fn hold(&self) -> std::io::Result<Option<File>> {
        if let Some(folder) = self.lock_file.parent() {
            fs::create_dir_all(folder)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&self.lock_file)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Whether the user has to sign in again.
    pub fn expired(&self) -> bool {
        self.lock().expired
    }
}

enum Task {
    Forget,
    Sync(u64, SignIn),
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) {
    if let Err(error) = thread::Builder::new().name(name.to_owned()).spawn(run) {
        tracing::warn!("{name}: no thread: {error}");
    }
}

/// An error in words for the user.
fn words(error: &Error) -> String {
    match error {
        Error::Network(moonmail_network::Error::LoginRejected) => {
            "Gmail did not take that. Use an app password, not your own, and the address it was made for.".to_owned()
        },
        Error::Network(error) if error.retryable_sync() => {
            "Gmail can't be reached. It is tried again by itself.".to_owned()
        },
        error => error.to_string(),
    }
}

/// An app password is 16 letters, which Google shows in groups of four. The
/// account's own password never works, so it is not even sent.
pub(crate) fn read_sign_in(email: &str, password: &str) -> Result<SignIn, String> {
    let email = email.trim().to_lowercase();
    validate_address(&email).map_err(|_| "That is not an email address.".to_owned())?;
    let password: String = password.split_whitespace().collect();
    if password.len() != 16 || !password.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err(
            "That is not an app password: it has 16 letters, and Google makes it for you."
                .to_owned(),
        );
    }
    Ok(SignIn {
        email,
        password: SecretString::from(password),
    })
}
