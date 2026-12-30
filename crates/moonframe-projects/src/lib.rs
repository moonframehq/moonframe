//! The `projects` native provider, for apps that work across many
//! repositories: every git repository under the project folders, with its
//! branch and changes, and for the one an app has open, its changed files,
//! its folders and one file's text. It runs git with the user's access, and
//! reads and writes only inside a project.
//!
//! Publishes `app.projects`:
//!
//! - `now`: the time, in Unix seconds, to the minute (views have no clock)
//! - `roots`: the project folders looked in, as `~/...`
//! - `projects`: up to [`MAX_PROJECTS`], most recently active first: `{ path,
//!   name, home (its project folder, as ~/...), branch, files, added,
//!   deleted, ahead, behind, time, subject, worktrees }`; `worktrees` are the
//!   repository's work trees, the main one first: `{ path, branch, primary }`
//! - `current`: the open project (the most recently active one until a
//!   message selects another), or absent: `{ path, name, home, branch, scope,
//!   added, deleted, count, truncated, files = { "<status>\t<added>\t
//!   <deleted>\t<path>" }, log = { { sha, subject, author, time } } }`; status
//!   is M, A, D or R, and untracked files are A
//! - `dirs`: the open project's open folders, by path from its root ("" is
//!   the root): `{ "<kind><name>" }`, kind d (a folder), f (a file), and D or
//!   F when git ignores it
//! - `file`: the file being read: `{ path, lines, total, truncated, binary,
//!   missing }`; asked for with `whole = true`, a text file of up to 256 KiB
//!   comes as `text` and `version` instead, exact, for an editor
//! - `forge`: what `gh` says of the open project, once asked: `{ path, prs =
//!   { { number, title, branch, author, draft, updated } }, runs = { { id,
//!   title, workflow, branch, status, conclusion, created } }, error? }`
//! - `action`: the last write's outcome: `{ id, action, ok, message | error }`
//! - `views`: the projects shown each on its own (`view` below), by key: `{
//!   path, files, dirs, file }` as in `current` and beside it, or `{ path,
//!   unknown = true }` when it is no project
//! - `running`: the write under way, by its action's name, or absent
//!
//! Messages, any combination of keys in one table: `select = "<path>"` opens
//! that project; `scope = "uncommitted" | "branch" | "last"` says which
//! changes `current` lists; `open = "a\na/b"` the open folders, one per line;
//! `complete = "a/b", cwd = "<project>"` also lists this folder for a
//! composer, independent of `open`, until the project changes; `read =
//! "<path>"` reads that file of the open project, false stops; `refresh =
//! true` looks again now; `forge = true` asks `gh` for pull requests and
//! workflow runs, again each minute while asked, false stops.
//!
//! `view = "<path>"`, with `open` and `read` as above (`whole = true` with
//! `read`: the file's exact text), shows the sender that project alone, in
//! the window it is in, and leaves `current` to the others. Answered `{
//! viewing = "<key>" }`: it is `app.projects.views[key]`, there at once,
//! `projects` still empty, when the first look through them is not over.
//! The last 24 views asked for are kept; one whose key is gone asks again.
//!
//! Writes, only from the mods named in `[settings] writers` (or the
//! comma-separated `MOONFRAME_PROJECTS_WRITERS`), one at a time and in the
//! background, so a signing key waiting for a tap holds nothing up: `commit =
//! "<message>", id = ...` stages everything in the open project and commits
//! it; `pull = true`, `push = true`; `worktree = "<name>", repo = "<path>"`
//! adds a work tree on a new branch `<name>`, in
//! `~/.moonframe/worktrees/<repo>/<name>`. The mods named in `[settings]
//! adders` may do that last one alone.
//!
//! With `[settings] git_workspace = true`, guarded `git-workspace`
//! instances have a separate, private request/reply protocol (see
//! `workspace`). No implicit selection, general writer grant or shared diffs.
//!
//! Saves, only from the mods named in `[settings] editors` and their
//! instances: `save = "<path>", project = "<path>", text = "...", version =
//! "<the version it was made from>", id?` writes a file already in that
//! project, and answers the mod `{ saved = "<path>", id?, ok, version | error,
//! conflict }`. One changed since that version is left as it is (`conflict`)
//! unless `over = true`. Such a mod should be `guarded`, so that one which
//! places it cannot write through it.
//!
//! The project folders are `MOONFRAME_PROJECTS` (colon-separated), else those
//! of `~/code ~/dev ~/src ~/Projects ~/projects ~/work ~/.herdr/worktrees
//! ~/.moonframe/worktrees` that exist, at each look. Each is searched two levels deep. Only what that finds, and
//! the work trees of it, can be opened or get a work tree: a mod cannot point
//! the provider at another folder to read it.

// keep-sorted start
mod edit;
mod git;
mod jobs;
mod kept;
mod open;
mod scan;
mod views;
mod workspace;
// keep-sorted end

use {
    jobs::{Done, Finished},
    kept::Kept,
    moonframe_core::Data,
    moonframe_providers::{Handle, Native, Origin, profile, to_json},
    open::Reader,
    scan::{Found, Summaries},
    serde_json::{Map, Value, json},
    std::{
        collections::BTreeSet,
        env,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
    views::{Ask, Views},
};

/// Projects listed.
const MAX_PROJECTS: usize = 40;
/// Open folders listed.
pub(crate) const MAX_DIRS: usize = 60;
/// Work trees listed per project.
pub(crate) const MAX_WORKTREES: usize = 12;
/// Seconds between asks to `gh`.
const FORGE_EVERY: u64 = 60;
/// Seconds between looks for projects.
const SCAN_EVERY: u64 = 15;
/// How often the open project is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(3);

pub fn native() -> Box<dyn Native> {
    Box::new(Provider::default())
}

/// `path` with forward slashes, the form git reports and every path here
/// is built and compared in.
fn slashed(path: String) -> String {
    if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path
    }
}

/// `path` with the home folder as `~`.
pub(crate) fn tilde(path: &str, home: &str) -> String {
    match path.strip_prefix(home) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => {
            format!("~{rest}")
        },
        _ => path.to_owned(),
    }
}

/// `path` with a leading `~` as the home folder.
fn expand(path: &str, home: &str) -> String {
    slashed(match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
        _ => path.to_owned(),
    })
}

/// The last part of a path, or `None` when it ends in a slash.
pub(crate) fn last_name(path: &str) -> Option<&str> {
    path.rsplit('/').next().filter(|name| !name.is_empty())
}

/// True as the app meant it: not false, nil, 0 or an empty string.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !matches!(text.as_str(), "" | "0"),
        Some(_) => true,
    }
}

/// A message's string (or number, as text); `None` for anything else.
fn text_of(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(match number.as_f64() {
            Some(float) if float.fract() == 0.0 && float.abs() < 1e15 => format!("{float:.0}"),
            _ => number.to_string(),
        }),
        _ => None,
    }
}

/// The paths of a message's `open`, one per line.
fn paths_of(open: &Value) -> Vec<String> {
    let open = text_of(Some(open)).unwrap_or_default();
    let open = open.split('\n').filter(|path| !path.is_empty());
    open.map(str::to_owned).collect()
}

fn scope_known(scope: &str) -> bool {
    matches!(scope, "uncommitted" | "branch" | "last")
}

/// A branch name a work tree may take.
fn branch_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c))
        && !name.contains("..")
}

/// Where this provider looks and whom it obeys.
struct Config {
    home: String,
    /// The project folders, there or not: the first project may be made
    /// after the app starts, and its folder with it.
    roots: Vec<String>,
    /// The mods that may write.
    writers: Vec<String>,
    /// The mods that may add a work tree, and write nothing else.
    adders: Vec<String>,
    /// The mods whose instances may save files.
    editors: Vec<String>,
    /// The file what the app asked for is kept in.
    kept: PathBuf,
}

impl Config {
    fn of(host: &Handle) -> Self {
        let home = slashed(
            env::var("HOME")
                .or_else(|_| env::var("USERPROFILE"))
                .unwrap_or_default(),
        );
        let wanted = env::var("MOONFRAME_PROJECTS").map_or_else(
            |_| {
                [
                    "code",
                    "dev",
                    "src",
                    "Projects",
                    "projects",
                    "work",
                    ".herdr/worktrees",
                    ".moonframe/worktrees",
                ]
                .map(|folder| format!("{home}/{folder}"))
                .to_vec()
            },
            |wanted| wanted.split(':').map(str::to_owned).collect(),
        );
        let roots = wanted.iter().map(|root| expand(root, &home)).collect();
        let settings = to_json(host.settings());
        let writers = env::var("MOONFRAME_PROJECTS_WRITERS").map_or_else(
            |_| {
                let listed = settings.get("writers").and_then(Value::as_array);
                let listed = listed.into_iter().flatten().filter_map(Value::as_str);
                listed.map(str::to_owned).collect()
            },
            |writers| {
                let writers = writers.split(',').map(str::trim);
                writers
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned)
                    .collect()
            },
        );
        let named = |key: &str| -> Vec<String> {
            let mods = settings.get(key).and_then(Value::as_array);
            let mods = mods.into_iter().flatten().filter_map(Value::as_str);
            mods.map(str::to_owned).collect()
        };
        let (adders, editors) = (named("adders"), named("editors"));
        let kept = kept::file(&home, profile());
        Self {
            home,
            roots,
            writers,
            adders,
            editors,
            kept,
        }
    }
}

/// Whether `gh` is wanted, and when it was last asked.
#[derive(Default)]
struct ForgeAsk {
    want: bool,
    at: u64,
    path: String,
    busy: bool,
}

struct Projects {
    config: Config,
    summaries: Summaries,
    state: Kept,
    /// A composer's folder, independent of the inspector's open ones.
    completion: Option<String>,
    projects: Vec<Value>,
    /// Every repository and work tree found, listed or not.
    known: BTreeSet<String>,
    last_scan: u64,
    /// The look through every project under way, by its number: an older
    /// one that comes in late is dropped.
    scanning: Option<u64>,
    scans: u64,
    /// The first look is over, so `projects` says something.
    scanned: bool,
    /// The projects shown each on its own.
    views: Views,
    host: Option<Handle>,
    last: Option<String>,
    action: Option<Value>,
    running: Option<String>,
    rescan: bool,
    forge: Option<Value>,
    ask: ForgeAsk,
    reader: Reader,
    finished: Finished,
}

impl Projects {
    fn new(config: Config) -> Self {
        let state = Kept::restore(&config.kept);
        Self {
            config,
            summaries: Summaries::default(),
            state,
            completion: None,
            projects: Vec::new(),
            known: BTreeSet::new(),
            last_scan: 0,
            scanning: None,
            scans: 0,
            scanned: false,
            views: Views::default(),
            host: None,
            last: None,
            action: None,
            running: None,
            rescan: false,
            forge: None,
            ask: ForgeAsk::default(),
            reader: Reader::default(),
            finished: Finished::default(),
        }
    }

    fn record_action(&mut self, name: &str, id: Option<Value>, result: Value) {
        let mut action = match result {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        let ok = truthy(action.get("ok"));
        action.insert("ok".to_owned(), json!(ok));
        action.insert("action".to_owned(), json!(name));
        action.insert("id".to_owned(), id.unwrap_or_else(|| json!(name)));
        self.action = Some(Value::Object(action));
        // Look again: a commit or a work tree changes what shows.
        self.rescan = true;
    }

    fn finish(&mut self, name: &str, id: Option<Value>, result: Value) {
        self.running = None;
        self.record_action(name, id, result);
    }

    /// Picks up what finished; whether anything did.
    fn collect(&mut self) -> bool {
        let finished = self.finished.take();
        let any = !finished.is_empty();
        for done in finished {
            match done {
                Done::Write { name, id, result } => self.finish(&name, id, result),
                Done::Workspace(reply) => {
                    self.running = None;
                    self.rescan = true;
                    if let Some(host) = &self.host {
                        reply.send(host);
                    }
                },
                Done::Forge(result) => {
                    self.ask.busy = false;
                    self.forge = Some(result);
                },
                Done::Scan { number, rows } if self.scanning == Some(number) => {
                    self.scanning = None;
                    self.land(rows);
                },
                Done::Scan { .. } => {},
            }
        }
        any
    }

    /// Runs `work` on a thread, and looks at what it found as it ends.
    fn start(&self, work: impl FnOnce() -> Done + Send + 'static) {
        let host = self.host.clone();
        self.finished.start(work, move || {
            if let Some(host) = &host {
                host.wake();
            }
        });
    }

    /// Whether the mod `from` may do the write `name`.
    fn may_write(&self, from: &str, name: &str) -> bool {
        let named = |mods: &[String]| mods.iter().any(|named| named == from);
        named(&self.config.writers) || (name == "worktree" && named(&self.config.adders))
    }

    /// Runs `work` as the write `name`, if `from` may and none is under way.
    fn write(
        &mut self,
        from: &str,
        name: &str,
        id: Option<Value>,
        work: impl FnOnce() -> Value + Send + 'static,
    ) {
        if !self.may_write(from, name) {
            let error = format!("`{from}` may not write; see MOONFRAME_PROJECTS_WRITERS");
            self.record_action(name, id, json!({ "ok": false, "error": error }));
        } else if let Some(running) = &self.running {
            let error = format!("{running} is still running");
            self.record_action(name, id, json!({ "ok": false, "error": error }));
        } else {
            self.running = Some(name.to_owned());
            let name = name.to_owned();
            self.start(move || Done::Write {
                result: work(),
                name,
                id,
            });
        }
    }

    /// The open project, when it is one the scan found: the home folder
    /// may be selected, but opens no repository, even if it is one.
    fn open_tree(&self) -> Option<String> {
        let dir = self.state.select.clone()?;
        let found = self.known.contains(&dir) && Path::new(&dir).join(".git").exists();
        found.then_some(dir)
    }

    /// Whether `path` may be selected: a repository or work tree found, or
    /// the home folder, which an app's Home picks to have none open.
    fn selectable(&mut self, path: &str) -> bool {
        path == self.config.home || self.knows(path)
    }

    fn write_or_refuse(
        &mut self,
        from: &str,
        name: &str,
        id: Option<Value>,
        work: impl FnOnce(&str) -> Value + Send + 'static,
    ) {
        match self.open_tree() {
            Some(dir) => self.write(from, name, id, move || work(&dir)),
            None => self.record_action(
                name,
                id,
                json!({ "ok": false, "error": "No work tree open" }),
            ),
        }
    }

    fn receive(&mut self, from: &str, msg: &Value) {
        if !msg.is_object() {
            return;
        }
        if let Some(path) = text_of(msg.get("select")) {
            let path = expand(&path, &self.config.home);
            if self.selectable(&path) && self.state.select.as_ref() != Some(&path) {
                self.state.select = Some(path);
                self.completion = None;
                self.state.open.clear();
                self.state.read = None;
            }
        }
        if let Some(scope) = text_of(msg.get("scope")).filter(|scope| scope_known(scope)) {
            self.state.scope = scope;
        }
        if let Some(open) = msg
            .get("open")
            .filter(|open| !open.is_array() && !open.is_object() && !open.is_boolean())
        {
            let open = paths_of(open).into_iter();
            self.state.open = open.map(|path| json!(path)).collect();
        }
        if msg.get("complete").is_some() && text_of(msg.get("cwd")) == self.state.select {
            self.completion = text_of(msg.get("complete"));
        }
        if msg.get("read").is_some() {
            self.state.read = text_of(msg.get("read"));
        }
        if msg.get("forge").is_some() {
            self.ask.want = truthy(msg.get("forge"));
            if truthy(msg.get("refresh")) {
                self.ask.at = 0;
            }
        }
        let id = msg
            .get("id")
            .filter(|id| text_of(Some(id)).is_some())
            .cloned();
        if let Some(message) = text_of(msg.get("commit")) {
            if self.open_tree().is_some() && message.trim().is_empty() {
                let error = "Write a message to commit with";
                self.record_action("commit", id.clone(), json!({ "ok": false, "error": error }));
            } else {
                self.write_or_refuse(from, "commit", id.clone(), move |dir| {
                    jobs::commit(dir, &message)
                });
            }
        }
        for what in ["pull", "push"] {
            if truthy(msg.get(what)) {
                self.write_or_refuse(from, what, id.clone(), move |dir| jobs::sync(dir, what));
            }
        }
        if let Some(name) = text_of(msg.get("worktree")) {
            let repo = text_of(msg.get("repo")).unwrap_or_default();
            let repo = expand(&repo, &self.config.home);
            if branch_name(&name) && self.knows(&repo) && Path::new(&repo).join(".git").exists() {
                let home = self.config.home.clone();
                self.write(from, "worktree", id, move || {
                    jobs::add_worktree(&repo, &name, &home)
                });
            } else {
                let error = "A branch name (letters, digits, . _ / -) in a repository";
                self.record_action("worktree", id, json!({ "ok": false, "error": error }));
            }
        }
        self.state.keep(&self.config.kept);
    }

    /// `path` as projects are known by: no `~`, no slash at the end.
    fn project_at(&self, path: &str) -> String {
        expand(path.trim_end_matches('/'), &self.config.home)
    }

    /// Shows `from`, in the window `origin`, the project its message asks
    /// to view; what to answer it.
    fn view(&mut self, origin: Origin, from: &str, msg: &Value) -> Option<Value> {
        let path = self.project_at(msg.get("view")?.as_str()?);
        // Look now if it is not among those found: it may be new.
        self.knows(&path);
        let key = self.views.ask(origin, from, Ask {
            path,
            open: msg.get("open").map(paths_of),
            read: msg.get("read").map(|read| text_of(Some(read))),
            whole: truthy(msg.get("whole")),
        });
        Some(json!({ "viewing": key }))
    }

    /// What to answer `from`, when its message is a save.
    fn save(&mut self, from: &str, msg: &Value) -> Option<Value> {
        let path = msg.get("save")?.as_str()?;
        let mut out = self.saved(from, path, msg);
        if let Some(project) = text_of(msg.get("project")) {
            self.views.touch(&self.project_at(&project));
        }
        out["saved"] = json!(path);
        if let Some(id) = msg.get("id") {
            out["id"] = id.clone();
        }
        Some(out)
    }

    fn saved(&self, from: &str, path: &str, msg: &Value) -> Value {
        // An instance (`project-editor#app`) counts as its mod here.
        let editor = from.split('#').next().unwrap_or(from);
        if from.contains('/') || !self.config.editors.iter().any(|name| name == editor) {
            return json!({ "ok": false, "error": format!("`{from}` may not save files") });
        }
        // Another window may have opened another project meanwhile.
        let project = text_of(msg.get("project")).map(|path| self.project_at(&path));
        let Some(dir) = project.filter(|dir| self.known.contains(dir)) else {
            return json!({ "ok": false, "error": "Not one of your projects" });
        };
        let Some(text) = msg.get("text").and_then(Value::as_str) else {
            return json!({ "ok": false, "error": "No text to save" });
        };
        let base = msg.get("version").and_then(Value::as_str);
        let over = truthy(msg.get("over"));
        if base.is_none() && !over {
            return json!({ "ok": false, "error": "Say which version it was made from" });
        }
        edit::save(&dir, &edit::Save {
            path,
            text,
            base: base.filter(|_| !over),
        })
    }

    /// Whether `path` is a repository or work tree found, looking again if
    /// not: it may have been made a moment ago. Finding the repositories is
    /// quick; only a work tree elsewhere needs git to ask each of them.
    fn knows(&mut self, path: &str) -> bool {
        if !self.known.contains(path) {
            let found = scan::find_projects(&self.config.roots);
            self.known.extend(found.into_iter().map(|found| found.path));
        }
        if !self.known.contains(path) && Path::new(path).join(".git").exists() {
            self.scan(scan::now());
        }
        self.known.contains(path)
    }

    fn ask_forge(&mut self, dir: &str, now: u64) {
        let recent = self.ask.path == dir && now.saturating_sub(self.ask.at) < FORGE_EVERY;
        if !self.ask.want || self.ask.busy || recent {
            return;
        }
        self.ask.path = dir.to_owned();
        self.ask.at = now;
        self.ask.busy = true;
        let dir = dir.to_owned();
        self.start(move || Done::Forge(jobs::ask_forge(&dir)));
    }

    /// Looks at every project on a thread: hundreds of them take seconds,
    /// and the open one is not to wait for the rest.
    fn begin_scan(&mut self, now: u64) {
        if self.scanning.is_some() {
            // What asked may be newer than what it reads: once more after.
            self.rescan = true;
            return;
        }
        self.rescan = false;
        self.last_scan = now;
        self.scans += 1;
        self.scanning = Some(self.scans);
        let (number, roots) = (self.scans, self.config.roots.clone());
        let (home, mut summaries) = (self.config.home.clone(), self.summaries.clone());
        self.start(move || {
            let found = scan::find_projects(&roots);
            summaries.of(&found, &home);
            Done::Scan {
                number,
                rows: (found, summaries),
            }
        });
    }

    /// Looks at every project now.
    fn scan(&mut self, now: u64) {
        self.rescan = false;
        self.scanning = None;
        self.last_scan = now;
        let found = scan::find_projects(&self.config.roots);
        let mut summaries = std::mem::take(&mut self.summaries);
        summaries.of(&found, &self.config.home);
        self.land((found, summaries));
    }

    /// Takes in what a look found.
    fn land(&mut self, (found, summaries): (Vec<Found>, Summaries)) {
        let mut projects = summaries.rows(&found);
        self.summaries = summaries;
        self.scanned = true;
        self.known = projects
            .iter()
            .flat_map(|project| {
                let trees = project["worktrees"].as_array().into_iter().flatten();
                std::iter::once(&project["path"]).chain(trees.map(|tree| &tree["path"]))
            })
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        // Asked for while the look was under way: made since, perhaps.
        let asked = self.state.select.iter().chain(self.views.paths());
        let missing: BTreeSet<String> = asked
            .filter(|path| !self.known.contains(*path))
            .cloned()
            .collect();
        if !missing.is_empty() {
            let again = scan::find_projects(&self.config.roots);
            let again = again.into_iter().map(|found| found.path);
            self.known
                .extend(again.filter(|path| missing.contains(path)));
        }
        projects.sort_by_key(|project| std::cmp::Reverse(project["time"].as_u64().unwrap_or(0)));
        projects.truncate(MAX_PROJECTS);
        for project in &mut projects {
            if let Some(trees) = project["worktrees"].as_array_mut() {
                trees.truncate(MAX_WORKTREES);
            }
        }
        self.projects = projects;
        // What was kept may be gone, or may never have been one of these.
        let (known, home) = (&self.known, &self.config.home);
        let kept = self.state.select.take();
        self.state.select = kept.filter(|path| known.contains(path) || path == home);
        // Until an app picks one, the most recently active project is open.
        if self.state.select.is_none() {
            let first = self
                .projects
                .first()
                .and_then(|project| project["path"].as_str());
            self.state.select = first.map(str::to_owned);
        }
    }

    fn current(&mut self, out: &mut Map<String, Value>, now: u64) {
        let Some(dir) = self.open_tree().filter(|dir| Path::new(dir).is_dir()) else {
            return;
        };
        let parent = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
        let this = [Found {
            path: dir.clone(),
            group: parent.to_owned(),
        }];
        let rows = self.summaries.of(&this, &self.config.home);
        let info = rows.first().cloned().unwrap_or(Value::Null);
        let mut current = open::changes(&dir, &self.state.scope);
        current.insert("path".to_owned(), json!(dir));
        for key in ["name", "home", "branch"] {
            current.insert(key.to_owned(), info[key].clone());
        }
        current.insert("scope".to_owned(), json!(self.state.scope));
        current.insert("log".to_owned(), json!(open::commit_log(&dir)));
        out.insert("current".to_owned(), Value::Object(current));
        self.ask_forge(&dir, now);
        if let Some(forge) = self
            .forge
            .as_ref()
            .filter(|forge| forge["path"] == dir.as_str())
        {
            out.insert("forge".to_owned(), forge.clone());
        }
        let mut wanted = vec![String::new()];
        wanted.extend(self.completion.clone());
        wanted.extend(
            self.state
                .open
                .iter()
                .filter_map(|path| text_of(Some(path))),
        );
        out.insert(
            "dirs".to_owned(),
            Value::Object(open::listings(&dir, &wanted)),
        );
        if let Some(read) = self.state.read.clone().filter(|read| open::inside(read)) {
            out.insert("file".to_owned(), self.reader.read(&dir, &read, false));
        }
    }

    /// What to publish, when it changed. `force` looks for projects again,
    /// which shows once that look is over.
    fn emit(&mut self, force: bool) -> Option<Value> {
        let now = scan::now();
        if force || self.rescan || now.saturating_sub(self.last_scan) >= SCAN_EVERY {
            self.begin_scan(now);
        }
        if !self.scanned && self.views.is_empty() {
            return None;
        }
        let home = self.config.home.clone();
        let roots = self.config.roots.iter().filter(|r| Path::new(r).is_dir());
        let roots: Vec<String> = roots.map(|r| tilde(r, &home)).collect();
        // To the minute: ages show no finer, and a clock that ticks every
        // look would publish, and redraw, with nothing else new.
        let out = json!({ "available": true, "now": now - now % 60, "roots": roots,
            "projects": self.projects });
        let mut out = match out {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        self.current(&mut out, now);
        if let Some(action) = &self.action {
            out.insert("action".to_owned(), action.clone());
        }
        if !self.views.is_empty() {
            let known = &self.known;
            let views = self.views.look(|path| known.contains(path));
            out.insert("views".to_owned(), views);
        }
        if let Some(running) = &self.running {
            out.insert("running".to_owned(), json!(running));
        }
        let out = Value::Object(out);
        let text = out.to_string();
        if self.last.as_ref() == Some(&text) {
            return None;
        }
        self.last = Some(text);
        Some(out)
    }
}

#[derive(Default)]
struct Provider {
    projects: Option<Projects>,
    looked: Option<Instant>,
}

impl Provider {
    fn emit(&mut self, host: &Handle, force: bool) {
        self.looked = Some(Instant::now());
        let published = self
            .projects
            .as_mut()
            .and_then(|projects| projects.emit(force));
        if let Some(value) = published {
            host.publish_json(&value);
        }
    }
}

impl Native for Provider {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let mut projects = Projects::new(Config::of(host));
        projects.host = Some(host.clone());
        self.projects = Some(projects);
        self.emit(host, true);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        let finished = self.projects.as_mut().is_some_and(Projects::collect);
        let due = self
            .looked
            .is_none_or(|looked| looked.elapsed() >= LOOK_EVERY);
        if finished || due {
            // A write asked for another look itself (`rescan`).
            self.emit(host, false);
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        if let Some(projects) = &mut self.projects {
            let message = to_json(&message);
            if message.get("git").is_some() {
                projects.workspace(host, from, message);
                return;
            }
            let answer = projects
                .save(from, &message)
                .or_else(|| projects.view(host.origin(), from, &message));
            if let Some(answer) = answer {
                // What is there now first, for the editor to go on from.
                self.emit(host, false);
                match moonframe_providers::from_json(&answer) {
                    Ok(answer) => host.send(from, answer),
                    Err(error) => host.fail(error.to_string()),
                }
                return;
            }
            projects.receive(from, &message);
        }
        self.emit(host, true);
    }
}

#[cfg(test)]
mod tests;
