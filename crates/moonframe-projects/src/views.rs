//! The projects shown each on its own, `app.projects.views`: one for each
//! mod or instance that asked, in each of the app's windows. `current` is
//! one for the whole app; two windows on two projects would take it from
//! each other.

use {
    crate::{
        MAX_DIRS,
        open::{self, Reader},
    },
    moonframe_providers::Origin,
    serde_json::{Map, Value, json},
    std::{
        collections::BTreeMap,
        path::Path,
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    },
};

/// Views kept, the last asked for first: nobody says when one closes.
const MAX_VIEWS: usize = 24;
/// A view nobody touched for this long is looked at less often.
const QUIET_AFTER: Duration = Duration::from_secs(1800);
/// How often, then.
const QUIET_EVERY: Duration = Duration::from_secs(30);

struct View {
    key: String,
    origin: Origin,
    from: String,
    path: String,
    open: Vec<String>,
    read: Option<String>,
    /// The file is wanted whole, to edit.
    whole: bool,
    reader: Reader,
    asked: Instant,
    looked: Option<Instant>,
    shown: Value,
}

pub(crate) struct Views {
    views: Vec<View>,
    /// Starts every key, and is no other provider's: a restarted one's keys
    /// must not name what an editor asked the last for.
    run: String,
    made: u64,
}

impl Default for Views {
    fn default() -> Self {
        static RUNS: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_nanos());
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        Self {
            views: Vec::new(),
            run: format!("{now:x}-{}-{run}", std::process::id()),
            made: 0,
        }
    }
}

/// What a message asks a view to show; what it leaves out stays.
pub(crate) struct Ask {
    pub(crate) path: String,
    pub(crate) open: Option<Vec<String>>,
    /// The file to read, or none any more.
    pub(crate) read: Option<Option<String>>,
    pub(crate) whole: bool,
}

impl Views {
    /// Shows `from`, in the window `origin`, what it asks for; the key of
    /// its view.
    pub(crate) fn ask(&mut self, origin: Origin, from: &str, ask: Ask) -> String {
        let at = self
            .views
            .iter()
            .position(|view| view.origin == origin && view.from == from);
        let mut view = match at {
            Some(at) => self.views.remove(at),
            None => {
                self.made += 1;
                View {
                    key: format!("{}-{}", self.run, self.made),
                    origin,
                    from: from.to_owned(),
                    path: ask.path.clone(),
                    open: Vec::new(),
                    read: None,
                    whole: false,
                    reader: Reader::default(),
                    asked: Instant::now(),
                    looked: None,
                    shown: Value::Null,
                }
            },
        };
        if view.path != ask.path {
            view.path = ask.path;
            view.open.clear();
            view.read = None;
        }
        if let Some(mut open) = ask.open {
            open.truncate(MAX_DIRS);
            view.open = open;
        }
        if let Some(read) = ask.read {
            view.read = read;
            view.whole = ask.whole;
        }
        view.asked = Instant::now();
        view.looked = None;
        let key = view.key.clone();
        self.views.insert(0, view);
        self.views.truncate(MAX_VIEWS);
        key
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    /// The projects shown.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &String> {
        self.views.iter().map(|view| &view.path)
    }

    /// `path` was just worked on: its views look again at the next look.
    pub(crate) fn touch(&mut self, path: &str) {
        for view in self.views.iter_mut().filter(|view| view.path == path) {
            view.asked = Instant::now();
        }
    }

    /// Every view as it is now, by key. `known` says whether a path is one
    /// of the projects.
    pub(crate) fn look(&mut self, known: impl Fn(&str) -> bool) -> Value {
        // Two views of one project ask git once.
        let mut changed: BTreeMap<String, Value> = BTreeMap::new();
        let mut out = Map::new();
        for view in &mut self.views {
            let quiet = view.asked.elapsed() > QUIET_AFTER;
            let rest = quiet && view.looked.is_some_and(|at| at.elapsed() < QUIET_EVERY);
            if !rest {
                view.looked = Some(Instant::now());
                view.shown = view.now(known(&view.path), &mut changed);
            }
            out.insert(view.key.clone(), view.shown.clone());
        }
        Value::Object(out)
    }
}

impl View {
    fn now(&mut self, known: bool, changed: &mut BTreeMap<String, Value>) -> Value {
        let dir = &self.path;
        if !known || !Path::new(dir).join(".git").exists() {
            return json!({ "path": dir, "unknown": true });
        }
        let files = changed
            .entry(dir.clone())
            .or_insert_with(|| open::changes(dir, "uncommitted")["files"].take())
            .clone();
        let mut wanted = vec![String::new()];
        wanted.extend(self.open.iter().cloned());
        let mut out = json!({ "path": dir, "files": files, "dirs": open::listings(dir, &wanted) });
        if let Some(read) = self.read.as_ref().filter(|read| open::inside(read)) {
            out["file"] = self.reader.read(dir, read, self.whole);
        }
        out
    }
}
