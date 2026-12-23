//! Pure-Rust git history per note over `gitoxide` (`gix`): auto-init, atomic
//! actor-attributed commits, external-edit absorption, rename-following per-node
//! logs, diffs, restore (as a new commit), and history-derived authorship locks.

// keep-sorted start
mod cache;
mod locks;
mod log;
mod repo;
mod trust;
// keep-sorted end

use {
    crate::Error,
    serde::Serialize,
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    },
};

pub use locks::LOCK_HISTORY_DEPTH;

/// Longest one walk down the commit chain may take. Each step is bounded,
/// but a `.git` from elsewhere may chain thousands of costly ones, and the
/// walks run on the provider's one thread: past this a log comes back
/// short, a rename goes unfollowed, authorship is partial (so locked), and a
/// day's summary is refused.
pub(crate) const WALK_DEADLINE: std::time::Duration = std::time::Duration::from_secs(2);

/// Pages of a note's history searched for the path it had at a commit.
const MAX_MOVED_PAGES: usize = 20;

/// Most note text one search of a commit's tree reads (see `read_by_id`).
const MAX_SEARCH_BYTES: usize = 64 * 1024 * 1024;

/// The message of the commit snapshotting what a vault held when its history began.
pub(crate) const INITIAL_MESSAGE: &str = "Initialize vault history";

/// The trailer marking a commit that only moved a note and rewrote the links
/// to it: such a commit does not take authorship of the text it touched.
const MOVE_TRAILER: &str = "Moonbase-Change: move";

/// The message of a commit moving note `from` to `to`.
pub(crate) fn move_message(from: &str, to: &str) -> String {
    moved(&format!("Rename {from} -> {to}"))
}

/// `summary` (one line) marked as a commit that only moved notes or
/// rewrote links to them.
pub(crate) fn moved(summary: &str) -> String {
    format!("{summary}\n\n{MOVE_TRAILER}")
}

/// Default author email domain when a host app does not override it.
pub const AUTHOR_DOMAIN: &str = "moonbase.local";

/// Declares [`Actor`] once: each variant with its key and display name, from
/// which the enum, [`Actor::ALL`] and both lookups are generated.
macro_rules! actors {
    ($($variant:ident => $key:literal, $name:literal;)+) => {
        /// Who made a change: stored as the git commit author and used to derive locks.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
        #[serde(rename_all = "lowercase")]
        pub enum Actor {
            $($variant,)+
        }

        impl Actor {
            pub const ALL: &[Actor] = &[$(Actor::$variant,)+];

            pub fn key(self) -> &'static str {
                match self {
                    $(Self::$variant => $key,)+
                }
            }

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }
        }
    };
}

actors! {
    // keep-sorted start
    Assistant => "assistant", "Assistant";
    Capture => "capture", "Capture";
    External => "external", "You (external editor)";
    Import => "import", "Import";
    Seed => "seed", "Seed";
    You => "you", "You";
    // keep-sorted end
}

impl Actor {
    pub fn email(self) -> String {
        format!("{}@{AUTHOR_DOMAIN}", self.key())
    }

    /// Whether this actor is human (and therefore locks what it touches against automated actors).
    pub fn is_human(self) -> bool {
        matches!(self, Self::You | Self::External)
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|actor| actor.key() == key)
    }

    /// Parses a commit author email into an [`Actor`] when it matches `<key>@<domain>`
    /// (supports `moonbase.local` as well as imported MS-HUB `knowledge.ms-hub.invalid`).
    pub fn from_email(email: &str) -> Option<Self> {
        let (local, domain) = email.split_once('@')?;
        if domain == AUTHOR_DOMAIN || domain == "knowledge.ms-hub.invalid" {
            return Self::from_key(local);
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HistoryEntry {
    pub oid: String,
    pub actor: Option<Actor>,
    pub author_name: String,
    /// Commit timestamp in epoch milliseconds.
    pub at_ms: i64,
    pub message: String,
    /// Whether this commit only moved the note (see [`move_message`]).
    pub moved: bool,
    pub parent: Option<String>,
    /// The file's path at this commit (may differ from current path across renames).
    pub path: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangedPath {
    pub path: String,
    pub change: ChangeKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    /// `"equal"`, `"insert"`, or `"delete"`.
    pub tag: &'static str,
    pub line: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NodeDiff {
    pub path: String,
    pub from_oid: String,
    pub to_oid: String,
    pub lines: Vec<DiffLine>,
}

/// Who last changed a block, property, link entry, or section.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangedBy {
    pub actor: Option<Actor>,
    pub author_name: String,
    pub at_ms: i64,
}

impl ChangedBy {
    /// Human actors (and unknown external committers) lock against automated writers.
    pub fn locks_automated(&self) -> bool {
        self.actor.is_none_or(Actor::is_human)
    }
}

/// Protection for a frontmatter link list: links a human added (`kept`) and links
/// a human explicitly removed (`refused`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LinkLocks {
    pub kept: Vec<String>,
    pub refused: Vec<String>,
}

/// Per-node authorship derived from walking git history.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Authorship {
    pub blocks: BTreeMap<String, Option<ChangedBy>>,
    pub properties: BTreeMap<String, Option<ChangedBy>>,
    pub entries: BTreeMap<String, BTreeMap<String, (Option<ChangedBy>, bool)>>,
    pub lists: Vec<String>,
    pub sections: BTreeMap<String, Option<ChangedBy>>,
    /// Whether the walk stopped before the end of history in view (too much
    /// text to read), so links a person removed may be missing.
    #[serde(skip)]
    pub partial: bool,
    /// Who added each line of the body, by its text: one entry per copy, so
    /// a copy someone adds takes nothing from the one already there.
    #[serde(skip)]
    pub lines: BTreeMap<String, Vec<Option<ChangedBy>>>,
}

/// Effective locks derived from [`Authorship`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Locks {
    pub blocks: Vec<String>,
    pub properties: Vec<String>,
    pub entries: BTreeMap<String, LinkLocks>,
    pub sections: Vec<String>,
    /// See [`Authorship::partial`]: no relation may be added by an agent.
    #[serde(skip)]
    pub partial: bool,
    /// The body's lines a person wrote, by their text, once per copy of theirs.
    #[serde(skip)]
    pub lines: Vec<String>,
}

impl Locks {
    /// Whether anything in the note is a person's.
    pub fn any(&self) -> bool {
        !self.lines.is_empty()
            || !self.blocks.is_empty()
            || !self.properties.is_empty()
            || !self.entries.is_empty()
            || !self.sections.is_empty()
    }

    pub fn is_block_locked(&self, anchor: &str) -> bool {
        self.blocks.iter().any(|b| b == anchor)
    }

    pub fn is_property_locked(&self, key: &str) -> bool {
        self.properties.iter().any(|k| k == key)
    }

    pub fn is_link_kept(&self, key: &str, target: &str) -> bool {
        let wanted = crate::text::key(target);
        self.entries
            .get(key)
            .is_some_and(|l| l.kept.iter().any(|k| crate::text::key(k) == wanted))
    }

    pub fn is_link_refused(&self, key: &str, target: &str) -> bool {
        let wanted = crate::text::key(target);
        self.entries
            .get(key)
            .is_some_and(|l| l.refused.iter().any(|r| crate::text::key(r) == wanted))
    }

    pub fn is_section_locked(&self, title: &str) -> bool {
        let wanted = crate::parse::section_key(title);
        self.sections
            .iter()
            .any(|s| crate::parse::section_key(s) == wanted)
    }
}

/// Handle to a vault's gitoxide repository.
pub struct History {
    root: PathBuf,
    git_dir: PathBuf,
    cache: cache::WalkCache,
    /// The commits the app made: the only ones believed for authorship.
    made: trust::Made,
}

impl History {
    /// Opens the vault's `.git` repository, or initializes one on `main` (with a
    /// safe `.gitignore` and an initial commit of existing notes) when absent.
    ///
    /// Authorship is believed only for the commits the app makes, listed
    /// beside `index_file`, outside the vault.
    pub fn open_or_init(root: &Path, index_file: Option<&Path>) -> Result<Self, Error> {
        let (git_dir, initial) = repo::open_or_init_repo(root)?;
        let made = trust::Made::load(root, index_file);
        if let Some(oid) = initial {
            made.record(&oid)?;
        }
        Ok(Self::with(root, git_dir, made))
    }

    /// Opens an existing `.git` repository without initializing one. With no
    /// list of the commits the app made, none is believed for authorship.
    pub fn open_existing(root: &Path) -> Option<Self> {
        let repo = gix::open(root).ok()?;
        trust::check_location(root, &repo).ok()?;
        let git_dir = repo.git_dir().to_path_buf();
        Some(Self::with(root, git_dir, trust::Made::default()))
    }

    fn with(root: &Path, git_dir: PathBuf, made: trust::Made) -> Self {
        Self {
            root: root.to_path_buf(),
            git_dir,
            cache: cache::WalkCache::default(),
            made,
        }
    }

    fn open_repo(&self) -> Result<gix::Repository, Error> {
        let repo =
            gix::open(&self.root).map_err(|error| Error::Invalid(format!("git open: {error}")))?;
        trust::check_quickly(&self.root, &repo)?;
        Ok(repo)
    }

    /// Current `HEAD` commit hash, or `None` if the repository has no commits yet.
    pub fn head_oid(&self) -> Result<Option<String>, Error> {
        let repo = self.open_repo()?;
        Ok(repo::head_commit_id(&repo).map(|id| id.to_string()))
    }

    /// Commits the listed vault-relative paths (reading current bytes from disk,
    /// or recording deletions for missing files). Returns `Ok(None)` when nothing
    /// changed relative to `HEAD`.
    pub fn commit_paths(
        &self,
        paths: &[&str],
        actor: Actor,
        message: &str,
    ) -> Result<Option<String>, Error> {
        self.commit_paths_at(paths, actor, message, now_secs())
    }

    /// Like [`History::commit_paths`] with an explicit UTC epoch timestamp (seconds).
    pub fn commit_paths_at(
        &self,
        paths: &[&str],
        actor: Actor,
        message: &str,
        at_secs: i64,
    ) -> Result<Option<String>, Error> {
        let _lock = repo::WriteLock::acquire(&self.git_dir)?;
        let repo = self.open_repo()?;
        let oid = repo::commit_disk_paths(&repo, &self.root, paths, actor, message, at_secs)?;
        if let Some(oid) = &oid {
            self.made.record(oid)?;
        }
        Ok(oid)
    }

    /// Scans the worktree for files edited, created, or deleted outside Moonbase
    /// (respecting `.gitignore` / hidden folders / `attachments/`) and commits
    /// them as [`Actor::External`]. Returns `(oid, changed_paths)` if anything changed.
    pub fn absorb_external(&self) -> Result<Option<(String, Vec<ChangedPath>)>, Error> {
        self.absorb_external_except(&|_| false)
    }

    /// [`History::absorb_external`], leaving the paths `held` names for the
    /// change still writing them (an agent's run) to commit as its own.
    pub fn absorb_external_except(
        &self,
        held: &dyn Fn(&str) -> bool,
    ) -> Result<Option<(String, Vec<ChangedPath>)>, Error> {
        let _lock = repo::WriteLock::acquire(&self.git_dir)?;
        let repo = self.open_repo()?;
        let absorbed = repo::absorb_external(&repo, &self.root, now_secs(), held)?;
        if let Some((oid, _)) = &absorbed {
            self.made.record(oid)?;
        }
        Ok(absorbed)
    }

    /// The vault paths whose files differ from `HEAD`, sorted.
    pub fn dirty_paths(&self) -> Result<Vec<String>, Error> {
        let repo = self.open_repo()?;
        repo::dirty_paths(&repo, &self.root)
    }

    /// Per-node commit log, following renames across commits by frontmatter `id:`.
    pub fn log_path(
        &self,
        path: &str,
        limit: usize,
        before_oid: Option<&str>,
    ) -> Result<Vec<HistoryEntry>, Error> {
        let repo = self.open_repo()?;
        let head = repo::head_commit_id(&repo).map(|id| id.to_string());
        let key = (path.to_string(), limit, before_oid.map(str::to_string));
        if let Some(rows) = self.cache.log(head.as_deref(), &key) {
            return Ok(rows);
        }
        let rows = log::log_path(&repo, path, limit, before_oid)?;
        self.cache.keep_log(head.as_deref(), key, &rows);
        Ok(rows)
    }

    /// Vault-wide commit log, newest first.
    pub fn log_all(
        &self,
        limit: usize,
        before_oid: Option<&str>,
    ) -> Result<Vec<HistoryEntry>, Error> {
        let repo = self.open_repo()?;
        log::log_all(&repo, limit, before_oid)
    }

    /// Reads `path` as UTF-8 text at commit `oid`.
    pub fn read(&self, oid: &str, path: &str) -> Result<Option<String>, Error> {
        let repo = self.open_repo()?;
        let id = gix::ObjectId::from_hex(oid.as_bytes())
            .map_err(|error| Error::Invalid(format!("invalid oid {oid}: {error}")))?;
        // A version too large to read is an error, never taken for none.
        if !repo::blob_fits(&repo, id, path) {
            return Err(Error::Invalid(format!(
                "{path} at {oid} is too large to read"
            )));
        }
        Ok(
            repo::blob_at(&repo, id, path)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        )
    }

    /// Every path in commit `oid`, sorted.
    pub fn paths_at(&self, oid: &str) -> Result<Vec<String>, Error> {
        let repo = self.open_repo()?;
        let id = gix::ObjectId::from_hex(oid.as_bytes())
            .map_err(|error| Error::Invalid(format!("invalid oid {oid}: {error}")))?;
        repo::paths_at(&repo, id)
    }

    /// Paths added, modified, or deleted by commit `oid` relative to its first parent.
    pub fn changes(&self, oid: &str) -> Result<Vec<ChangedPath>, Error> {
        let repo = self.open_repo()?;
        let id = gix::ObjectId::from_hex(oid.as_bytes())
            .map_err(|error| Error::Invalid(format!("invalid oid {oid}: {error}")))?;
        repo::commit_changes(&repo, id)
    }

    /// Paths changed between two commits `from_oid..to_oid`.
    pub fn diff_commits(&self, from_oid: &str, to_oid: &str) -> Result<Vec<ChangedPath>, Error> {
        let repo = self.open_repo()?;
        let from = gix::ObjectId::from_hex(from_oid.as_bytes())
            .map_err(|error| Error::Invalid(format!("invalid oid {from_oid}: {error}")))?;
        let to = gix::ObjectId::from_hex(to_oid.as_bytes())
            .map_err(|error| Error::Invalid(format!("invalid oid {to_oid}: {error}")))?;
        let from_tree = repo
            .find_commit(from)
            .ok()
            .and_then(|c| c.tree_id().ok())
            .map(|id| id.detach());
        let to_tree = repo
            .find_commit(to)
            .map_err(|e| Error::Invalid(format!("commit {to_oid}: {e}")))?
            .tree_id()
            .map_err(|e| Error::Invalid(format!("tree {to_oid}: {e}")))?
            .detach();
        repo::tree_diff(&repo, from_tree, to_tree)
    }

    /// Line diff of `path` between `from_oid` and `to_oid` (or current working tree when `to_oid` is `None`).
    pub fn diff_node(
        &self,
        path: &str,
        from_oid: &str,
        to_oid: Option<&str>,
    ) -> Result<NodeDiff, Error> {
        let file = crate::vault_file(&self.root, path)?;
        // Content a person removed stays out of reach of the views that show diffs.
        if !repo_has_file(&file) {
            return Err(Error::NotFound(path.to_string()));
        }
        // A synced folder may bring a file of any size: past what a note
        // may be, there is no diff of it.
        let Some(working) = read_capped(&file) else {
            return Err(Error::Invalid(format!(
                "{path} is larger than {} bytes",
                crate::scan::MAX_FILE
            )));
        };
        let repo = self.open_repo()?;
        let working = || String::from_utf8_lossy(&working).into_owned();
        let mut from_text = self.read(from_oid, path)?;
        let (to_label, mut to_text) = match to_oid {
            Some(oid) => (oid.to_string(), self.read(oid, path)?),
            None => ("working".to_string(), Some(working())),
        };
        // A renamed note has no blob at its current path in older commits:
        // follow it by its frontmatter `id:`.
        let id = to_text
            .iter()
            .chain(from_text.iter())
            .find_map(|text| crate::parse(path, text).id);
        if let Some(id) = id {
            if from_text.is_none() {
                from_text = self.read_moved(&repo, path, from_oid, &id)?;
            }
            if to_text.is_none()
                && let Some(oid) = to_oid
            {
                to_text = self.read_moved(&repo, path, oid, &id)?;
            }
        }
        let (from_text, to_text) = (from_text.unwrap_or_default(), to_text.unwrap_or_default());
        Ok(log::diff_texts(
            path, from_oid, &to_label, &from_text, &to_text,
        ))
    }

    /// The text of the note carrying frontmatter `id` at commit `oid`, wherever it lived then.
    fn read_by_id(
        &self,
        repo: &gix::Repository,
        oid: &str,
        id: &str,
    ) -> Result<Option<String>, Error> {
        let commit = gix::ObjectId::from_hex(oid.as_bytes())
            .map_err(|error| Error::Invalid(format!("invalid oid {oid}: {error}")))?;
        Ok(log::find_by_id(repo, commit, id)?
            .map(|(_, bytes)| String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// The text at commit `oid` of the note now at `path` carrying `id`,
    /// which lived elsewhere then: at the path its own history (following
    /// its renames) gives for that commit, else at the one note with that
    /// `id:` there. Never one of several sharing it, which may be a copy
    /// planted to pass for it.
    fn read_moved(
        &self,
        repo: &gix::Repository,
        path: &str,
        oid: &str,
        id: &str,
    ) -> Result<Option<String>, Error> {
        let mut before: Option<String> = None;
        for _ in 0..MAX_MOVED_PAGES {
            let page = self.log_path(path, 500, before.as_deref())?;
            if let Some(entry) = page.iter().find(|entry| entry.oid == oid) {
                if let Some(old) = &entry.path
                    && let Some(text) = self.read(oid, old)?
                    && log::frontmatter_id(text.as_bytes()).as_deref() == Some(id)
                {
                    return Ok(Some(text));
                }
                break;
            }
            match page.last() {
                Some(last) => before = Some(last.oid.clone()),
                None => break,
            }
        }
        self.read_by_id(repo, oid, id)
    }

    /// The text of the note now at `path` as it was at commit `oid`: read
    /// at `path` when that version is the same note (the same frontmatter
    /// `id:`), or else wherever its `id:` lived then, however far back.
    /// Another note that once had this path is never taken for it.
    pub fn read_note_at(&self, path: &str, oid: &str) -> Result<Option<String>, Error> {
        let repo = self.open_repo()?;
        let now = crate::vault_file(&self.root, path)
            .ok()
            .and_then(|file| read_capped(&file))
            .or_else(|| {
                repo::head_commit_id(&repo).and_then(|head| repo::blob_at(&repo, head, path))
            });
        let id = now.as_deref().and_then(log::frontmatter_id);
        let at_path = self.read(oid, path)?;
        match id {
            None => Ok(at_path),
            Some(id) => match at_path {
                Some(text) if log::frontmatter_id(text.as_bytes()).as_deref() == Some(&id) => {
                    Ok(Some(text))
                },
                _ => self.read_moved(&repo, path, oid, &id),
            },
        }
    }

    /// Whether the vault holds a note at `path` now.
    pub(crate) fn holds(&self, path: &str) -> bool {
        crate::vault_file(&self.root, path).is_ok_and(|file| file.is_file())
    }

    /// Walks up to `depth` commits of `path` to attribute blocks, properties,
    /// link-list entries, and `##` sections to their last author.
    pub fn authorship(&self, path: &str, depth: usize) -> Result<Authorship, Error> {
        let repo = self.open_repo()?;
        locks::walk_authorship(&repo, path, depth, &|oid| self.made.believes(oid))
    }

    /// Effective locks derived from `path`'s commit history.
    /// Kept until `HEAD` moves, since walking the history is the costly part.
    pub fn locks(&self, path: &str) -> Result<Locks, Error> {
        let head = self.head_oid()?;
        // Commits another app on this vault made since: believe them now.
        if self.made.refresh() {
            self.cache.clear();
        }
        if let Some(locks) = self.cache.locks(head.as_deref(), path) {
            return Ok(locks);
        }
        let locks = self.authorship(path, LOCK_HISTORY_DEPTH)?.locks();
        self.cache.keep_locks(head.as_deref(), path, &locks);
        Ok(locks)
    }
}

/// `file`'s bytes, or `None` when it cannot be read or holds more than a
/// note may (`scan::MAX_FILE`): read through a limit, so a file growing
/// after its size was checked is caught too.
fn read_capped(file: &Path) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .ok()?
        .take(crate::scan::MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= crate::scan::MAX_FILE).then_some(bytes)
}

/// Whether `file` is a regular, non-symlink file.
fn repo_has_file(file: &Path) -> bool {
    std::fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file())
}

pub(crate) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}
