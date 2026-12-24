//! What a page keeps, held by the host on a thread of the page's own: what
//! it reports is read, merged and saved there, and its files are read there,
//! never on the window's turn.
//!
//! The page names each value it keeps and reports only those that changed,
//! so one with thousands (a drawing's elements) costs what changed.

use {
    crate::{browser::folder::storage::storage_file, hosted::Home},
    futures::channel::{mpsc::UnboundedSender, oneshot},
    moonframe_core::Data,
    moonframe_providers::from_json,
    serde::Deserialize,
    serde_json::{Map, Value},
    std::{
        collections::{BTreeMap, HashMap},
        fs,
        io::Write as _,
        path::{Path, PathBuf},
        sync::{
            Arc, LazyLock, Mutex, PoisonError, Weak,
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
        },
        time::{Duration, Instant},
    },
};

/// How long changes gather before they are saved.
const SETTLE: Duration = Duration::from_millis(400);
/// The most a page may keep, and report at once.
const MAX_KEPT: usize = 64 * 1024 * 1024;
const TOO_MUCH: &str = "it keeps more than 64 MB";
/// The most bytes of reports waiting to be read.
const MAX_WAITING: usize = 2 * MAX_KEPT;
/// The longest message a page may send its mod.
const MAX_SENT: usize = 1024 * 1024;
/// Messages closer together than this wait: a page sending in a loop must
/// not keep the window busy.
const SEND_GAP: Duration = Duration::from_millis(8);
/// How long quitting waits for a page's values to be saved.
const QUIT: Duration = Duration::from_secs(3);

/// What the view hears of its page.
#[derive(Debug, PartialEq)]
pub(super) enum Told {
    /// Its sandbox holds: the folder may be shown.
    Verified,
    /// The page listens.
    Ready,
    /// A message for the mod.
    Sent(Data),
    /// Why it can't be shown.
    Failed(String),
    /// What it keeps was saved, or why it could not be.
    Saved(Result<(), String>),
}

type Job = Box<dyn FnOnce(&mut Kept) + Send>;

enum Ask {
    Report(String),
    Run(Job),
    Save(Sender<()>),
}

/// Where the page `id` of the mod `owner` keeps its values, under `folder`.
pub(super) fn file(folder: &Path, owner: &str, id: &str) -> PathBuf {
    storage_file(folder, owner, id)
}

/// A file in use: by a page, and by the thread that may still be saving what
/// the last one left.
struct InUse {
    page: Weak<Store>,
    /// The page is going away ([`super::leaving`]): another may open.
    leaving: Arc<AtomicBool>,
    /// Disconnects as that thread ends, with everything saved.
    saved: Receiver<()>,
}

impl InUse {
    fn shown(&self) -> bool {
        self.page.strong_count() > 0 && !self.leaving.load(Ordering::Relaxed)
    }

    fn ended(&self) -> bool {
        self.page.strong_count() == 0
            && matches!(self.saved.try_recv(), Err(TryRecvError::Disconnected))
    }
}

/// The pages open, by file: two views of one would each save over the
/// other's.
static OPEN: LazyLock<Mutex<HashMap<PathBuf, InUse>>> = LazyLock::new(Mutex::default);

/// Saves what is left of every page, as the app quits, one closed just now
/// included.
pub(crate) fn flush() {
    let mut open = Vec::new();
    let mut closed = Vec::new();
    (OPEN.lock().unwrap_or_else(PoisonError::into_inner)).retain(|_, used| {
        let page = used.page.upgrade();
        let shown = page.is_some();
        open.extend(page);
        if !shown {
            closed.push(std::mem::replace(&mut used.saved, mpsc::channel().1));
        }
        shown
    });
    let until = Instant::now() + QUIT;
    let waits: Vec<_> = open
        .iter()
        .map(|store| {
            let (done, wait) = mpsc::channel();
            let _ = store.asks.send(Ask::Save(done));
            wait
        })
        .collect();
    for wait in waits.into_iter().chain(closed) {
        let _ = wait.recv_timeout(until.saturating_duration_since(Instant::now()));
    }
}

/// A handle on what a page keeps; the last one dropped saves and ends it.
pub(super) struct Store {
    asks: Sender<Ask>,
    told: UnboundedSender<Told>,
    waiting: Arc<AtomicUsize>,
    leaving: Arc<AtomicBool>,
}

impl Store {
    /// Opens what is kept in `file` (in memory alone without one) for the
    /// page in `folder`, as the Luau file in `home` names it. The disk waits
    /// for the thread.
    pub(super) fn open(
        file: Option<PathBuf>,
        home: Home,
        folder: String,
        told: UnboundedSender<Told>,
    ) -> Result<Arc<Self>, String> {
        let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        open.retain(|_, open| !open.ended());
        let used = file.as_ref().and_then(|file| open.get(file));
        if used.is_some_and(InUse::shown) {
            return Err("it is open in another window".to_owned());
        }
        // The page before may still be saving: its thread ends first, however
        // quickly they are opened one after the other.
        let before = file.as_ref().and_then(|file| open.remove(file));
        let (saving, saved) = mpsc::channel::<()>();
        let (asks, asked) = mpsc::channel();
        let (path, telling) = (file.clone(), told.clone());
        let waiting = Arc::new(AtomicUsize::new(0));
        let read = waiting.clone();
        std::thread::Builder::new()
            .name("web-view".to_owned())
            .spawn(move || {
                let _saving = saving;
                if let Some(before) = before {
                    let _ = before.saved.recv();
                }
                let mut kept = Kept::open(path, telling);
                kept.serve(&home, &folder);
                keep(kept, &asked, &read);
            })
            .map_err(|error| error.to_string())?;
        let store = Arc::new(Self {
            asks,
            told,
            waiting,
            leaving: Arc::default(),
        });
        if let Some(file) = file {
            let page = Arc::downgrade(&store);
            let leaving = store.leaving.clone();
            open.insert(file, InUse {
                page,
                leaving,
                saved,
            });
        }
        Ok(store)
    }

    /// The page is going away: its file may be opened again, by one that
    /// waits for what this one still saves.
    pub(super) fn leave(&self) {
        self.leaving.store(true, Ordering::Relaxed);
    }

    /// Answers once the page says it has kept all it had, and that is here.
    pub(super) fn settled(&self) -> oneshot::Receiver<()> {
        let (done, settled) = oneshot::channel();
        self.run(move |kept| kept.settling.push(done));
        settled
    }

    pub(super) fn tell(&self, told: Told) {
        let _ = self.told.unbounded_send(told);
    }

    /// Takes what the page sent.
    pub(super) fn report(&self, body: String) {
        let bytes = body.len();
        if bytes > MAX_KEPT || self.waiting.load(Ordering::Relaxed) + bytes > MAX_WAITING {
            tracing::warn!("web view: a report of {bytes} bytes is more than a page may send");
            return;
        }
        self.waiting.fetch_add(bytes, Ordering::Relaxed);
        let _ = self.asks.send(Ask::Report(body));
    }

    /// Runs `job` with what is kept, on its thread.
    pub(super) fn run(&self, job: impl FnOnce(&mut Kept) + Send + 'static) {
        let _ = self.asks.send(Ask::Run(Box::new(job)));
    }
}

/// Does as asked until every handle is gone, saving a while after a change.
fn keep(mut kept: Kept, asked: &Receiver<Ask>, waiting: &AtomicUsize) {
    let mut save_at: Option<Instant> = None;
    loop {
        let ask = match save_at {
            Some(at) => asked.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => asked.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match ask {
            Ok(Ask::Report(body)) => {
                waiting.fetch_sub(body.len(), Ordering::Relaxed);
                if kept.take(&body) {
                    save_at.get_or_insert_with(|| Instant::now() + SETTLE);
                }
            },
            Ok(Ask::Run(job)) => job(&mut kept),
            Ok(Ask::Save(done)) => {
                if save_at.take().is_some() {
                    kept.save();
                }
                let _ = done.send(());
            },
            Err(RecvTimeoutError::Timeout) => {
                save_at = None;
                kept.save();
            },
            Err(RecvTimeoutError::Disconnected) => {
                if save_at.is_some() {
                    kept.save();
                }
                return;
            },
        }
    }
}

/// What the page sends ([`super::HOST`]).
#[derive(Default, Deserialize)]
#[serde(default)]
struct Report {
    ready: bool,
    settled: bool,
    keep: Map<String, Value>,
    #[serde(deserialize_with = "some")]
    send: Option<Value>,
}

/// A `null` sent is a message too.
fn some<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(from).map(Some)
}

pub(super) struct Kept {
    file: Option<PathBuf>,
    /// The page's folder; empty, which serves nothing, until it is found.
    root: PathBuf,
    told: UnboundedSender<Told>,
    /// Each value as JSON.
    values: BTreeMap<String, String>,
    bytes: usize,
    sent: Option<Instant>,
    /// Who waits for the page to say it has kept all it had.
    settling: Vec<oneshot::Sender<()>>,
    /// The last save failed, or could not be tried.
    unsaved: bool,
}

impl Kept {
    fn open(file: Option<PathBuf>, told: UnboundedSender<Told>) -> Self {
        let mut kept = Self {
            file,
            root: PathBuf::new(),
            told,
            values: BTreeMap::new(),
            bytes: 0,
            sent: None,
            settling: Vec::new(),
            unsaved: false,
        };
        if let Err(error) = kept.load() {
            tracing::warn!("web view: {error}");
            // Never saved over: it may be all there is of the user's work.
            kept.file = None;
            kept.problem(error);
        }
        kept
    }

    fn load(&mut self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let wrong = |error: String| format!("{} can't be read ({error})", file.display());
        let values: Map<String, Value> = match fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| wrong(e.to_string()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(wrong(error.to_string())),
        };
        for (name, value) in values {
            self.set(name, &value);
        }
        Ok(())
    }

    /// Serves the page in `folder`, named from the Luau file in `home`, if
    /// it is in the same package.
    pub(super) fn serve(&mut self, home: &Home, folder: &str) {
        self.root = PathBuf::new();
        match page_folder(home, folder) {
            Ok(root) => self.root = root,
            Err(error) => {
                let _ = self.told.unbounded_send(Told::Failed(error));
            },
        }
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    fn set(&mut self, name: String, value: &Value) -> bool {
        let next = (!value.is_null()).then(|| value.to_string());
        let before = self.values.get(&name);
        if before == next.as_ref() {
            return false;
        }
        let size = |text: &String| name.len() + text.len();
        self.bytes -= before.map_or(0, size);
        self.bytes += next.as_ref().map_or(0, size);
        match next {
            Some(next) => self.values.insert(name, next),
            None => self.values.remove(&name),
        };
        true
    }

    fn problem(&mut self, error: String) {
        self.unsaved = true;
        let _ = self.told.unbounded_send(Told::Saved(Err(error)));
    }

    /// Takes a report; true when what is kept changed.
    fn take(&mut self, body: &str) -> bool {
        let report: Report = match serde_json::from_str(body) {
            Ok(report) => report,
            Err(error) => {
                tracing::warn!("web view: {error}");
                return false;
            },
        };
        if report.ready {
            let _ = self.told.unbounded_send(Told::Ready);
        }
        if let Some(sent) = report.send {
            self.send(&sent, body.len());
        }
        let mut changed = false;
        if self.bytes + body.len() > 2 * MAX_KEPT {
            self.problem(TOO_MUCH.to_owned());
            return false;
        }
        for (name, value) in report.keep {
            changed |= self.set(name, &value);
        }
        if report.settled {
            for done in self.settling.drain(..) {
                let _ = done.send(());
            }
        }
        changed
    }

    fn send(&mut self, sent: &Value, bytes: usize) {
        let data = if bytes > MAX_SENT {
            Err(format!("over {MAX_SENT} bytes"))
        } else {
            from_json(sent).map_err(|error| error.to_string())
        };
        match data {
            Ok(data) => {
                if let Some(at) = self.sent {
                    std::thread::sleep(SEND_GAP.saturating_sub(at.elapsed()));
                }
                self.sent = Some(Instant::now());
                let _ = self.told.unbounded_send(Told::Sent(data));
            },
            Err(error) => tracing::warn!("web view: a message is dropped: {error}"),
        }
    }

    /// What is kept, as JSON.
    fn json(&self) -> String {
        let mut out = String::with_capacity(self.bytes + 8 * self.values.len() + 2);
        out.push('{');
        for (name, value) in &self.values {
            if out.len() > 1 {
                out.push(',');
            }
            out.push_str(&Value::from(name.as_str()).to_string());
            out.push(':');
            out.push_str(value);
        }
        out.push('}');
        out
    }

    /// The host's script, with what is kept.
    pub(super) fn script(&self) -> Vec<u8> {
        // As text to parse: quicker than a literal of that size, and no
        // `__proto__` in it means anything.
        let text = Value::String(self.json()).to_string();
        super::HOST
            .replacen("KEPT)", &format!("{text})"), 1)
            .into_bytes()
    }

    fn save(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        if self.bytes > MAX_KEPT {
            self.problem(TOO_MUCH.to_owned());
            return;
        }
        match write(file, &self.json()) {
            Ok(()) if self.unsaved => {
                self.unsaved = false;
                let _ = self.told.unbounded_send(Told::Saved(Ok(())));
            },
            Ok(()) => {},
            Err(error) => {
                tracing::warn!("web view {}: {error}", file.display());
                self.problem(error);
            },
        }
    }
}

/// The folder of a page: `folder` from the Luau file in `home`, inside the
/// same package, with an `index.html`.
fn page_folder(home: &Home, folder: &str) -> Result<PathBuf, String> {
    let missing = || format!("`{folder}` is no folder of this package with an index.html");
    let root = (home.folder.join(folder).canonicalize()).map_err(|_| missing())?;
    let package = home.package.canonicalize().map_err(|_| missing())?;
    (root.starts_with(package) && root.join("index.html").is_file())
        .then_some(root)
        .ok_or_else(missing)
}

/// Writes `text` to `file` whole, in place of what was there at once.
fn write(file: &Path, text: &str) -> Result<(), String> {
    let write = || {
        let folder = file.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(folder)?;
        let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
        temporary.write_all(text.as_bytes())?;
        temporary.persist(file).map_err(|error| error.error)?;
        Ok(())
    };
    write().map_err(|error: std::io::Error| error.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "store_tests.rs"]
mod tests;
