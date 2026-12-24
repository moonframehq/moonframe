//! A drawing, kept by the host on a thread of its own: what the page reports
//! is read, merged and saved there, never on the window's turn.
//!
//! The file is a plain `.excalidraw` one, which excalidraw.com opens too,
//! with one field more: `moonframe.given`, what the mod listed last, so the
//! next launch still tells what the user changed from what the mod did.

use {
    crate::browser::folder::storage::storage_file,
    futures::channel::mpsc::UnboundedSender,
    serde::Deserialize,
    serde_json::{Map, Value, json},
    std::{
        collections::{HashMap, HashSet},
        fs,
        io::Write as _,
        path::{Path, PathBuf},
        sync::{
            Arc, LazyLock, Mutex, PoisonError, Weak,
            mpsc::{self, RecvTimeoutError, Sender},
        },
        time::{Duration, Instant},
    },
};

/// How long changes gather before they are saved.
const SETTLE: Duration = Duration::from_millis(400);
/// The most a page may report at once: a few pictures.
const MAX_REPORT: usize = 64 * 1024 * 1024;
/// How long quitting waits for a drawing to be saved.
const QUIT: Duration = Duration::from_secs(3);

/// What a drawing tells its view.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Told {
    /// The page has the drawing.
    Ready,
    /// The drawing in words.
    Outline(String),
    /// The user clicked a link in it.
    Link(String),
    /// It was saved, or why it could not be.
    Saved(Result<(), String>),
}

type Job = Box<dyn FnOnce(&mut Drawing) + Send>;

enum Ask {
    Report(String),
    Run(Job),
    Save(Sender<()>),
}

/// The drawing `id` of the mod `owner`, under `folder`.
pub(super) fn file(folder: &Path, owner: &str, id: &str) -> PathBuf {
    storage_file(folder, owner, id).with_extension("excalidraw")
}

/// The drawings open, by file: two views of one would each save over the
/// other's.
static OPEN: LazyLock<Mutex<HashMap<PathBuf, Weak<Store>>>> = LazyLock::new(Mutex::default);

/// Saves what is left of every open drawing, as the app quits.
pub(crate) fn flush() {
    let open: Vec<_> = OPEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
        .filter_map(Weak::upgrade)
        .collect();
    let until = Instant::now() + QUIT;
    let waits: Vec<_> = open
        .iter()
        .map(|store| {
            let (done, wait) = mpsc::channel();
            let _ = store.asks.send(Ask::Save(done));
            wait
        })
        .collect();
    for wait in waits {
        let _ = wait.recv_timeout(until.saturating_duration_since(Instant::now()));
    }
}

/// A handle on an open drawing; the last one dropped saves and ends it.
pub(super) struct Store {
    asks: Sender<Ask>,
}

impl Store {
    /// Opens the drawing kept in `file` (in memory alone without one),
    /// called `name` in what it exports. Reading it waits for the thread.
    pub(super) fn open(
        file: Option<PathBuf>,
        name: &str,
        told: UnboundedSender<Told>,
    ) -> Result<Arc<Self>, String> {
        let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
        open.retain(|_, store| store.strong_count() > 0);
        if file.as_ref().is_some_and(|file| open.contains_key(file)) {
            return Err("This drawing is open in another window.".to_owned());
        }
        let (asks, asked) = mpsc::channel();
        let (path, name) = (file.clone(), name.to_owned());
        std::thread::Builder::new()
            .name("excalidraw".to_owned())
            .spawn(move || keep(Drawing::open(path, name, told), &asked))
            .map_err(|error| error.to_string())?;
        let store = Arc::new(Self { asks });
        if let Some(file) = file {
            open.insert(file, Arc::downgrade(&store));
        }
        Ok(store)
    }

    /// Takes what the page sent.
    pub(super) fn report(&self, body: String) {
        if body.len() <= MAX_REPORT {
            let _ = self.asks.send(Ask::Report(body));
        } else {
            tracing::warn!("excalidraw: a report of {} bytes is too long", body.len());
        }
    }

    /// Runs `job` with the drawing, on its thread.
    pub(super) fn run(&self, job: impl FnOnce(&mut Drawing) + Send + 'static) {
        let _ = self.asks.send(Ask::Run(Box::new(job)));
    }
}

/// Does as asked until every handle is gone, saving a while after a change.
fn keep(mut drawing: Drawing, asked: &mpsc::Receiver<Ask>) {
    let mut save_at: Option<Instant> = None;
    loop {
        let ask = match save_at {
            Some(at) => asked.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => asked.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match ask {
            Ok(Ask::Report(body)) => {
                if drawing.take(&body) {
                    save_at.get_or_insert_with(|| Instant::now() + SETTLE);
                }
            },
            Ok(Ask::Run(job)) => job(&mut drawing),
            Ok(Ask::Save(done)) => {
                if save_at.take().is_some() {
                    drawing.save();
                }
                let _ = done.send(());
            },
            Err(RecvTimeoutError::Timeout) => {
                save_at = None;
                drawing.save();
            },
            Err(RecvTimeoutError::Disconnected) => {
                if save_at.is_some() {
                    drawing.save();
                }
                return;
            },
        }
    }
}

/// What the page sends: only what changed.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Report {
    ready: bool,
    elements: Vec<Value>,
    gone: HashSet<String>,
    files: Map<String, Value>,
    look: Option<Map<String, Value>>,
    given: Option<Map<String, Value>>,
    outline: Option<String>,
    link: Option<String>,
}

/// A drawing as its file has it.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Kept {
    elements: Vec<Value>,
    #[serde(rename = "appState")]
    look: Map<String, Value>,
    files: Map<String, Value>,
    moonframe: Own,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Own {
    given: Map<String, Value>,
}

pub(super) struct Drawing {
    file: Option<PathBuf>,
    name: String,
    told: UnboundedSender<Told>,
    kept: Kept,
    /// Where each element is in `kept.elements`, by id.
    places: HashMap<String, usize>,
    /// The last save failed, or could not be tried.
    unsaved: bool,
}

fn id(element: &Value) -> Option<&str> {
    element.get("id").and_then(Value::as_str)
}

impl Drawing {
    fn open(file: Option<PathBuf>, name: String, told: UnboundedSender<Told>) -> Self {
        let mut drawing = Self {
            file,
            name,
            told,
            kept: Kept::default(),
            places: HashMap::new(),
            unsaved: false,
        };
        if let Err(error) = drawing.load() {
            tracing::warn!("excalidraw: {error}");
            // Never saved over: it may be all there is of a drawing.
            drawing.file = None;
            drawing.unsaved = true;
            let _ = drawing.told.unbounded_send(Told::Saved(Err(error)));
        }
        drawing.place();
        drawing
    }

    fn load(&mut self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let wrong = |error: String| format!("{} can't be read ({error})", file.display());
        match fs::read(file) {
            Ok(bytes) => {
                self.kept = serde_json::from_slice(&bytes).map_err(|e| wrong(e.to_string()))?;
                Ok(())
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(wrong(error.to_string())),
        }
    }

    fn place(&mut self) {
        self.kept.elements.retain(|element| id(element).is_some());
        self.places = self
            .kept
            .elements
            .iter()
            .enumerate()
            .filter_map(|(at, element)| Some((id(element)?.to_owned(), at)))
            .collect();
    }

    /// Takes a report; true when the drawing changed.
    fn take(&mut self, body: &str) -> bool {
        let report: Report = match serde_json::from_str(body) {
            Ok(report) => report,
            Err(error) => {
                tracing::warn!("excalidraw: {error}");
                return false;
            },
        };
        for told in [
            report.ready.then_some(Told::Ready),
            report.outline.map(Told::Outline),
            report.link.map(Told::Link),
        ]
        .into_iter()
        .flatten()
        {
            let _ = self.told.unbounded_send(told);
        }
        let changed = !report.elements.is_empty()
            || !report.gone.is_empty()
            || !report.files.is_empty()
            || report.look.is_some()
            || report.given.is_some();
        for element in report.elements {
            let Some(name) = id(&element).map(str::to_owned) else {
                continue;
            };
            match self.places.get(&name) {
                Some(&at) => self.kept.elements[at] = element,
                None => {
                    self.places.insert(name, self.kept.elements.len());
                    self.kept.elements.push(element);
                },
            }
        }
        if !report.gone.is_empty() {
            self.kept
                .elements
                .retain(|element| id(element).is_none_or(|id| !report.gone.contains(id)));
            self.place();
        }
        self.kept.files.extend(report.files);
        if let Some(look) = report.look {
            self.kept.look = look;
        }
        if let Some(given) = report.given {
            self.kept.moonframe.given = given;
        }
        changed
    }

    /// The drawing as a file has it: what shows, bottom first, and the
    /// pictures it uses.
    fn document(&self) -> Value {
        let mut elements: Vec<&Value> = self
            .kept
            .elements
            .iter()
            .filter(|element| element.get("isDeleted").and_then(Value::as_bool) != Some(true))
            .collect();
        // Excalidraw's order, a key that sorts as text; none goes last.
        elements.sort_by_key(|element| {
            let index = element.get("index").and_then(Value::as_str);
            (index.is_none(), index)
        });
        let used: HashSet<&str> = elements
            .iter()
            .filter_map(|element| element.get("fileId")?.as_str())
            .collect();
        let files: Map<String, Value> = self
            .kept
            .files
            .iter()
            .filter(|(id, _)| used.contains(id.as_str()))
            .map(|(id, file)| (id.clone(), file.clone()))
            .collect();
        json!({
            "type": "excalidraw",
            "version": 2,
            "source": "https://excalidraw.com",
            "elements": elements,
            "appState": self.kept.look,
            "files": files,
            "moonframe": { "given": self.kept.moonframe.given },
        })
    }

    /// The script that hands the page its drawing.
    pub(super) fn scene(&self) -> Vec<u8> {
        let mut scene = self.document();
        scene["name"] = json!(self.name);
        scene["given"] = scene["moonframe"]["given"].take();
        // As text to parse: quicker than a literal of that size, and no
        // `__proto__` in it means anything.
        let text = Value::String(scene.to_string());
        format!("window.__moonframeScene=JSON.parse({text});").into_bytes()
    }

    fn save(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        let result = write(file, &self.document());
        if let Err(error) = &result {
            tracing::warn!("excalidraw {}: {error}", file.display());
        }
        if result.is_err() || self.unsaved {
            self.unsaved = result.is_err();
            let _ = self.told.unbounded_send(Told::Saved(result));
        }
    }
}

/// Writes `document` to `file` whole, in place of what was there at once.
fn write(file: &Path, document: &Value) -> Result<(), String> {
    let write = || {
        let folder = file.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(folder)?;
        let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
        temporary.write_all(document.to_string().as_bytes())?;
        temporary.persist(file).map_err(|error| error.error)?;
        Ok(())
    };
    write().map_err(|error: std::io::Error| error.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "store_tests.rs"]
mod tests;
