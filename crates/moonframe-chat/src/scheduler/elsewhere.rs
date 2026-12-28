//! The scheduler on the user's other computers: which there are, putting it on
//! one, bringing it up to date and taking it away. `{ scheduler = "elsewhere",
//! op, host }` from the guarded page asks; `{ elsewhere = { hosts } }` tells it
//! how each stands.
//!
//! No computer is reached before the user presses its button. All that waits,
//! on files or the network, does so on a thread of its own. What is installed
//! where is in a file of the app's, with the credential that approves schedules
//! there: it is kept here, and never written there.

// keep-sorted start
mod program;
mod scripts;
#[cfg(test)]
mod tests;
// keep-sorted end

use {
    super::{PAGES, client},
    crate::send,
    moonframe_providers::Handle,
    moonframe_reach::{Computers, Fault, MARK, Machine, ScriptLimits},
    program::{Program, Target},
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        fs, io,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::Duration,
    },
};

/// The most a script says, a login shell's greeting included, in bytes.
const SAID: u64 = 128 << 10;
/// A script that neither reads nor says anything for this long lost its host.
const IDLE: Duration = Duration::from_secs(40);
/// How many times the page hears how far a copy is.
const PARTS: usize = 50;

/// What is installed on a computer.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Installed {
    /// Names its folder and service there.
    key: String,
    name: String,
    /// It goes on after the user logs out there.
    stays: bool,
    /// Approves schedules there. None until the first install said it.
    token: Option<String>,
    /// None while an install has not ended well.
    version: Option<String>,
}

/// What the app's file has.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The user wants no suggestion to install it.
    dismissed: bool,
    /// By the computer's id.
    hosts: BTreeMap<String, Installed>,
}

/// What a computer said it is.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Found {
    target: Target,
    /// Sheprd's chat program is there.
    chats: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    // keep-sorted start
    Check,
    Copy,
    Download,
    Start,
    Verify,
    // keep-sorted end
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Copy => "copy",
            Self::Download => "download",
            Self::Start => "start",
            Self::Verify => "verify",
        }
    }
}

/// What is being done with a computer, or was found out about it.
#[derive(Clone, Debug)]
enum Doing {
    // keep-sorted start
    Installing {
        found: Option<Found>,
        step: Step,
        sent: usize,
        size: usize,
    },
    Looking,
    Removing,
    /// The user reads what would be installed.
    Review(Found),
    /// The user stopped an install whose copy is on its way. The computer is
    /// not free before that has ended.
    Stopping,
    // keep-sorted end
}

struct Work {
    doing: Doing,
    /// Tells it from later work with the same computer, and ends it.
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
struct Inner {
    /// Ids and names, in the order to show them. None until they are read.
    known: Option<Vec<(String, String)>>,
    kept: Kept,
    work: BTreeMap<String, Work>,
    errors: BTreeMap<String, String>,
}

/// Everything its threads share.
struct Shared {
    computers: Computers,
    file: PathBuf,
    host: Handle,
    inner: Mutex<Inner>,
}

pub(super) struct Elsewhere(Arc<Shared>);

impl Drop for Elsewhere {
    fn drop(&mut self) {
        for work in self.0.lock().work.values() {
            work.stop.store(true, Ordering::Release);
        }
    }
}

impl Elsewhere {
    pub(super) fn new(host: &Handle, computers: Computers, store: &Path) -> Self {
        Self(Arc::new(Shared {
            computers,
            file: store.with_extension("schedulers.json"),
            host: host.clone(),
            inner: Mutex::default(),
        }))
    }

    pub(super) fn receive(&self, message: &Value) {
        let shared = &self.0;
        let id = message["host"].as_str().unwrap_or_default().to_owned();
        match message["op"].as_str() {
            Some("list") => run(shared, Shared::list),
            Some("look") => shared.begin(id, Doing::Looking, Shared::look),
            Some("install") => shared.begin(
                id,
                Doing::Installing {
                    found: None,
                    step: Step::Check,
                    sent: 0,
                    size: 0,
                },
                Shared::install,
            ),
            Some("remove") => shared.begin(id, Doing::Removing, Shared::remove),
            Some("stop") => shared.stop(&id),
            Some("dismiss") => run(shared, Shared::dismiss),
            _ => {},
        }
    }
}

fn run(shared: &Arc<Shared>, work: impl FnOnce(&Shared) + Send + 'static) {
    let shared = Arc::clone(shared);
    let spawned = thread::Builder::new()
        .name("schedules-elsewhere".into())
        .spawn(move || work(&shared));
    if let Err(error) = spawned {
        tracing::warn!("scheduler: cannot work on another computer: {error}");
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self) {
        let told = json!({ "elsewhere": self.lock().shared() });
        for page in PAGES {
            send(&self.host, page, &told);
        }
    }

    /// Reads which computers there are; none is reached.
    fn list(&self) {
        let known = self.computers.list();
        {
            let mut inner = self.lock();
            // Work that began meanwhile knows better than the file.
            if inner.known.is_none() {
                inner.kept = read(&self.file);
            }
            inner.known = Some(known);
        }
        self.publish();
    }

    fn dismiss(&self) {
        {
            let mut inner = self.lock();
            if inner.known.is_none() {
                return;
            }
            inner.kept.dismissed = true;
            if let Err(error) = write(&self.file, &inner.kept) {
                tracing::warn!("scheduler: {error}");
            }
        }
        self.publish();
    }

    /// Has `work` done with computer `id` on a thread, unless something is.
    fn begin(
        self: &Arc<Self>,
        id: String,
        doing: Doing,
        work: impl FnOnce(&Self, &str, &AtomicBool) -> Result<(), String> + Send + 'static,
    ) {
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut inner = self.lock();
            let known = inner.known.iter().flatten().any(|(known, _)| *known == id);
            let busy = inner
                .work
                .get(&id)
                .is_some_and(|work| !matches!(work.doing, Doing::Review(_)));
            if busy || !(known || inner.kept.hosts.contains_key(&id)) {
                return;
            }
            inner.errors.remove(&id);
            inner.work.insert(id.clone(), Work {
                doing,
                stop: Arc::clone(&stop),
            });
        }
        self.publish();
        run(self, move |shared| {
            let result = work(shared, &id, &stop);
            {
                let mut inner = shared.lock();
                if !inner.is_doing(&id, &stop) {
                    return;
                }
                let reviews = matches!(
                    inner.work.get(&id).map(|work| &work.doing),
                    Some(Doing::Review(_))
                );
                if !reviews {
                    inner.work.remove(&id);
                }
                if let Err(why) = result
                    && !stop.load(Ordering::Acquire)
                {
                    inner.errors.insert(id, why);
                }
            }
            shared.publish();
        });
    }

    /// The user stopped an install, or read enough of its review. Until the
    /// copy begins nothing is changed anywhere, so the computer is free at
    /// once. A whole copy is put to use, and a removal goes on.
    fn stop(&self, id: &str) {
        {
            let mut inner = self.lock();
            let Some(work) = inner.work.get_mut(id) else {
                return;
            };
            match work.doing {
                Doing::Removing
                | Doing::Stopping
                | Doing::Installing {
                    step: Step::Verify | Step::Start,
                    ..
                } => return,
                Doing::Installing {
                    step: Step::Copy, ..
                } => {
                    work.stop.store(true, Ordering::Release);
                    work.doing = Doing::Stopping;
                },
                _ => {
                    work.stop.store(true, Ordering::Release);
                    inner.work.remove(id);
                },
            }
        }
        self.publish();
    }

    /// Changes what is said of the work that `stop` ends, if it still goes on;
    /// whether it does.
    fn say(&self, id: &str, stop: &AtomicBool, change: impl FnOnce(&mut Doing)) -> bool {
        {
            let mut inner = self.lock();
            if !inner.is_doing(id, stop) {
                return false;
            }
            if let Some(work) = inner.work.get_mut(id) {
                change(&mut work.doing);
            }
        }
        self.publish();
        true
    }

    fn step(&self, id: &str, stop: &AtomicBool, next: Step) {
        self.say(id, stop, |doing| {
            if let Doing::Installing { step, .. } = doing {
                *step = next;
            }
        });
    }

    fn look(&self, id: &str, stop: &AtomicBool) -> Result<(), String> {
        let found = look(&self.machine(id)?)?;
        self.say(id, stop, |doing| *doing = Doing::Review(found));
        Ok(())
    }

    fn machine(&self, id: &str) -> Result<Machine, String> {
        let machine = self.computers.machine(id);
        let machine = machine.map_err(|fault| fault.told(&self.name(id)))?;
        machine.try_anew();
        Ok(machine)
    }

    fn name(&self, id: &str) -> String {
        self.lock().name(id)
    }

    fn install(&self, id: &str, stop: &AtomicBool) -> Result<(), String> {
        let machine = self.machine(id)?;
        let seen = look(&machine)?;
        let target = seen.target;
        self.say(id, stop, |doing| {
            if let Doing::Installing { found, step, .. } = doing {
                (*found, *step) = (Some(seen), Step::Download);
            }
        });
        let program = program::fetch(target)?;
        self.put(id, stop, &machine, target, &program)
    }

    /// Copies `program` to `machine` and has it run there.
    fn put(
        &self,
        id: &str,
        stop: &AtomicBool,
        machine: &Machine,
        target: Target,
        program: &Program,
    ) -> Result<(), String> {
        let total = program.bytes.len();
        // From here on the computer is this install's until it ends.
        let goes_on = self.say(id, stop, |doing| {
            if let Doing::Installing { step, size, .. } = doing {
                (*step, *size) = (Step::Copy, total);
            }
        });
        if !goes_on {
            return Err("stopped".to_owned());
        }
        // Known here before anything is there, so what is left of an install
        // that was cut off can be found, and removed.
        let kept = self.keep(id, |_| {})?;
        let fresh = kept.token.is_none();
        let script = scripts::install(&kept.key, target, total, &program.sum, fresh);
        let input = Sending {
            bytes: &program.bytes,
            sent: 0,
            told: 0,
            stop,
            tell: |now| {
                self.say(id, stop, |doing| {
                    if let Doing::Installing { sent, .. } = doing {
                        *sent = now;
                    }
                });
            },
        };
        let mut heard = Heard::default();
        let output = Listening {
            heard: &mut heard,
            line: Vec::new(),
            step: |next| self.step(id, stop, next),
        };
        // Stopping ends what is sent, not the script: cut short it changes
        // nothing there, and once it has it all it must be heard to the end.
        let never = AtomicBool::new(false);
        let result = machine.exchange(&script, input, output, limits(), &never);
        // Said before the service starts: it is kept even if that then fails.
        if let Some(token) = heard.token.take() {
            self.keep(id, |kept| kept.token = Some(token))?;
        }
        result.map_err(|fault| told(&fault, machine))?;
        if !heard.done {
            return Err(format!("{} gave no answer.", machine.name));
        }
        self.keep(id, |kept| {
            kept.version = Some(env!("CARGO_PKG_VERSION").to_owned());
            kept.stays = heard.stays;
        })?;
        Ok(())
    }

    fn remove(&self, id: &str, stop: &AtomicBool) -> Result<(), String> {
        let kept = self.lock().kept.hosts.get(id).cloned();
        let Some(kept) = kept else {
            return Ok(());
        };
        let machine = self.machine(id)?;
        let mut heard = Heard::default();
        let output = Listening {
            heard: &mut heard,
            line: Vec::new(),
            step: |_| {},
        };
        let script = scripts::remove(&kept.key);
        machine
            .exchange(&script, io::empty(), output, limits(), stop)
            .map_err(|fault| told(&fault, &machine))?;
        if !heard.done {
            return Err(format!("{} gave no answer.", machine.name));
        }
        let mut inner = self.lock();
        inner.kept.hosts.remove(id);
        write(&self.file, &inner.kept)
    }

    /// Changes, and saves, what is known to be on computer `id`.
    fn keep(&self, id: &str, change: impl FnOnce(&mut Installed)) -> Result<Installed, String> {
        let mut inner = self.lock();
        let name = inner.name(id);
        let kept = inner
            .kept
            .hosts
            .entry(id.to_owned())
            .or_insert_with(|| Installed {
                key: super::request().replace(|c: char| !c.is_ascii_alphanumeric(), ""),
                name,
                stays: false,
                token: None,
                version: None,
            });
        change(kept);
        let kept = kept.clone();
        write(&self.file, &inner.kept)?;
        Ok(kept)
    }
}

impl Inner {
    fn is_doing(&self, id: &str, stop: &AtomicBool) -> bool {
        self.work
            .get(id)
            .is_some_and(|work| std::ptr::eq(Arc::as_ptr(&work.stop), stop))
    }

    fn name(&self, id: &str) -> String {
        let known = self.known.iter().flatten().find(|(known, _)| known == id);
        let known = known.map(|(_, name)| name);
        let kept = self.kept.hosts.get(id).map(|kept| &kept.name);
        known.or(kept).cloned().unwrap_or_else(|| id.to_owned())
    }

    /// As the page gets it.
    fn shared(&self) -> Value {
        let known = self.known.iter().flatten().map(|(id, _)| id);
        // One no longer saved anywhere still has the scheduler.
        let gone = self
            .kept
            .hosts
            .keys()
            .filter(|id| !known.clone().any(|known| known == *id));
        let hosts: Vec<Value> = known.clone().chain(gone).map(|id| self.host(id)).collect();
        json!({ "hosts": hosts, "dismissed": self.kept.dismissed })
    }

    fn host(&self, id: &str) -> Value {
        let mut host = json!({
            "id": id, "name": self.name(id), "error": self.errors.get(id),
            "ssh_config": id.starts_with("ssh-config:"), "state": "new",
        });
        if let Some(kept) = self.kept.hosts.get(id) {
            let current = kept.version.as_deref() == Some(env!("CARGO_PKG_VERSION"));
            host["state"] = json!(if kept.version.is_some() {
                "on"
            } else {
                "unfinished"
            });
            host["update"] = json!(kept.version.is_some() && !current);
            host["stays"] = json!(kept.stays);
        }
        let found = match self.work.get(id).map(|work| &work.doing) {
            None => return host,
            Some(Doing::Looking) => {
                host["state"] = json!("looking");
                None
            },
            Some(Doing::Removing) => {
                host["state"] = json!("removing");
                None
            },
            Some(Doing::Stopping) => {
                host["state"] = json!("stopping");
                None
            },
            Some(Doing::Review(found)) => {
                host["state"] = json!("review");
                Some(found)
            },
            Some(Doing::Installing {
                found,
                step,
                sent,
                size,
            }) => {
                host["state"] = json!("installing");
                host["step"] = json!(step.name());
                (host["sent"], host["size"]) = (json!(sent), json!(size));
                found.as_ref()
            },
        };
        if let Some(found) = found {
            host["system"] = json!(found.target.name());
            host["mac"] = json!(found.target.is_mac());
            host["chats"] = json!(found.chats);
        }
        host
    }
}

fn limits() -> ScriptLimits {
    ScriptLimits {
        output: SAID,
        idle: IDLE,
    }
}

fn told(fault: &Fault, machine: &Machine) -> String {
    fault.told(&machine.name)
}

/// What `machine` is, where the scheduler can run on it.
fn look(machine: &Machine) -> Result<Found, String> {
    let said = machine.run(&scripts::look(), 4 << 10);
    let said = said.map_err(|fault| told(&fault, machine))?;
    found(&String::from_utf8_lossy(&said), &machine.name)
}

fn found(said: &str, name: &str) -> Result<Found, String> {
    let value = |key: &str| {
        said.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
            .unwrap_or_default()
    };
    let has = |word: &str| said.lines().any(|line| line == word);
    let (system, processor) = (value("system"), value("machine"));
    let target = Target::of(system, processor).ok_or_else(|| {
        format!("There is no scheduler for {name} ({system} {processor}). It runs on 64-bit Linux and macOS.")
    })?;
    if !has("services") {
        return Err(format!(
            "{name} has no systemd user services, which keep the scheduler running."
        ));
    }
    Ok(Found {
        target,
        chats: has("chats"),
    })
}

fn read(file: &Path) -> Kept {
    let read = match fs::read(file) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Kept::default(),
        Err(error) => {
            tracing::warn!("scheduler: {} is not read: {error}", file.display());
            return Kept::default();
        },
    };
    serde_json::from_slice(&read).unwrap_or_else(|error| {
        tracing::warn!("scheduler: {} is not read: {error}", file.display());
        Kept::default()
    })
}

fn write(file: &Path, kept: &Kept) -> Result<(), String> {
    let failed = |error: String| format!("This computer can't save what is installed: {error}");
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|error| failed(error.to_string()))?;
    }
    let text = serde_json::to_string(kept).map_err(|error| failed(error.to_string()))?;
    client::save(file, &text).map_err(|error| failed(error.to_string()))
}

/// The program on its way, telling now and then how much of it left. It breaks
/// off once stopped, unless all of it left.
struct Sending<'a, T> {
    bytes: &'a [u8],
    sent: usize,
    told: usize,
    stop: &'a AtomicBool,
    tell: T,
}

impl<T: FnMut(usize)> io::Read for Sending<'_, T> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.sent < self.bytes.len() && self.stop.load(Ordering::Acquire) {
            return Err(io::Error::other("stopped"));
        }
        let read = io::Read::read(&mut &self.bytes[self.sent..], into)?;
        self.sent += read;
        let part = (self.bytes.len() / PARTS).max(1);
        if self.sent - self.told >= part || (read > 0 && self.sent == self.bytes.len()) {
            self.told = self.sent;
            (self.tell)(self.sent);
        }
        Ok(read)
    }
}

#[derive(Default)]
struct Heard {
    /// The script itself speaks, not the login shell.
    began: bool,
    done: bool,
    stays: bool,
    token: Option<String>,
}

/// What a script says, line by line as it comes.
struct Listening<'a, S> {
    heard: &'a mut Heard,
    line: Vec<u8>,
    step: S,
}

impl<S: FnMut(Step)> io::Write for Listening<'_, S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for byte in bytes {
            if *byte != b'\n' {
                self.line.push(*byte);
                continue;
            }
            let line = std::mem::take(&mut self.line);
            let line = String::from_utf8_lossy(&line);
            let heard = &mut *self.heard;
            if !heard.began {
                heard.began = line == MARK;
                continue;
            }
            match line.as_ref() {
                "step verify" => (self.step)(Step::Verify),
                "step start" => (self.step)(Step::Start),
                "stays" => heard.stays = true,
                "done" => heard.done = true,
                line => {
                    let token = line.strip_prefix("token ").filter(|token| {
                        token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
                    });
                    if let Some(token) = token {
                        heard.token = Some(token.to_owned());
                    }
                },
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
