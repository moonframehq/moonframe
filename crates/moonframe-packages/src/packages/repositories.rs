//! Plugin repositories: a git repository, public or private, that holds
//! several plugins, and may list them in `moonframe-plugins.json` at its root
//! (see [`index`]) to spare the app looking for them. Adding one shows what it lists; each plugin is then
//! installed on its own.
//!
//! Speed is in what is not fetched. A repository is a bare clone in the
//! cache, one commit deep and without its files, so adding it costs its
//! folder names and the list, and installing a plugin only the files of that
//! plugin. The list is kept beside the clone, and shows at once from there.
//!
//! Everything here blocks, on the network, git or the disk: call it off the
//! main thread. `cache` is the app's own ([`crate::paths::cache`]).

use {
    crate::packages::{
        Approve, Contents, List, MANIFEST, Updated,
        git::{runner::Job, short},
        install::{put, recheck},
        plugins::{self, Ask, Listing, Meets, alone},
        save,
        source::{Source, package_name},
        writers_over,
    },
    serde::{Deserialize, Serialize},
    sha2::{Digest as _, Sha256},
    std::{
        cell::RefCell,
        collections::{BTreeMap, BTreeSet},
        fs,
        io::{ErrorKind, Write as _},
        path::{Path, PathBuf},
        time::{Duration, SystemTime},
    },
};

// keep-sorted start
pub(super) mod cli;
mod clone;
mod discover;
mod index;
// keep-sorted end

pub(super) use index::Entry;
pub use index::{FILE as INDEX, make as make_index};

/// The repositories added, in the app's own folder, and which version of
/// their plugins is installed. Apart from `packages.toml`, where an older
/// Moonframe refuses what it does not know.
const FILE: &str = "plugin-repositories.toml";
/// Where the clones are, in the cache.
const DIR: &str = "plugin-repositories";
/// What the id of a plugin from one starts with. Never a host, so it can't
/// be taken for a repository of its own.
const PREFIX: &str = "repository/";
/// How long what was fetched is new enough to show without asking again.
const FRESH: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Added {
    #[serde(default)]
    repository: BTreeMap<String, Remote>,
    /// By the plugin's id.
    #[serde(default)]
    installed: BTreeMap<String, Version>,
}

/// Where a repository is fetched from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Remote {
    url: String,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    reference: Option<String>,
}

/// The version of a plugin that is installed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Version {
    commit: String,
    /// Git's name for what its folder held: the same as long as nothing in
    /// it changed, whatever else did in the repository.
    tree: String,
    /// A digest of its files as they were installed, to tell that they were
    /// changed since.
    files: String,
}

/// Every file in the plugin at `folder`, relative to it and in order, but for
/// what is written there without anyone editing it: our own `.git`, the
/// Finder's notes, and a provider's lockfile and build. Whatever else is there
/// would be lost with the folder, so all of it counts.
fn files(folder: &Path) -> std::io::Result<BTreeSet<PathBuf>> {
    let written = |path: &Path| {
        let parts: Vec<_> = path.iter().filter_map(|part| part.to_str()).collect();
        matches!(
            parts.as_slice(),
            [".git"] | [.., ".DS_Store"] | ["providers", _, "Cargo.lock" | "target"]
        )
    };
    let mut found = BTreeSet::new();
    let mut within = vec![PathBuf::new()];
    while let Some(inside) = within.pop() {
        for entry in fs::read_dir(folder.join(&inside))? {
            let entry = entry?;
            let path = inside.join(entry.file_name());
            if written(&path) {
                continue;
            }
            // A link is a file here, never followed.
            if entry.file_type()?.is_dir() {
                within.push(path);
            } else {
                found.insert(path);
            }
        }
    }
    Ok(found)
}

/// A digest of the [`files`] of the plugin in `folder`.
pub(super) fn digest(folder: &Path) -> Result<String, String> {
    let failed = |error: std::io::Error| format!("{}: {error}", folder.display());
    let mut all = Sha256::new();
    let mut add = |bytes: &[u8]| {
        // Its length first, so no two sets of files read the same.
        all.update((bytes.len() as u64).to_le_bytes());
        all.update(bytes);
    };
    for file in files(folder).map_err(failed)? {
        let path = folder.join(&file);
        let link = path.symlink_metadata().map_err(failed)?.is_symlink();
        add(file.as_os_str().as_encoded_bytes());
        // Never followed: none was installed.
        if link {
            add(b"a link");
        } else {
            add(&fs::read(&path).map_err(failed)?);
        }
    }
    Ok(hex(&all.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A repository the user added.
#[derive(Clone, Debug, PartialEq)]
pub struct Repository {
    /// Cache identity includes the entire source URL and ref, unlike the display id.
    pub source: PathBuf,
    /// As a package's: `github.com/owner/repo`.
    pub id: String,
    /// Its name for people.
    pub name: String,
    /// What it lists for the app, by title.
    pub plugins: Vec<Listing>,
    /// It was not fetched for a while, or never.
    pub stale: bool,
}

/// Where a listed plugin's files come from.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Origin {
    /// The repository's id.
    pub(super) repository: String,
    remote: Remote,
    /// The clone, the commit listed, and the plugin's folder in it.
    clone: PathBuf,
    commit: String,
    folder: String,
}

/// The repository the plugin `id` came from, if it came from one the user
/// added.
pub fn repository_of(id: &str) -> Option<&str> {
    Some(id.strip_prefix(PREFIX)?.rsplit_once('/')?.0)
}

/// The id the plugin `name` of `repository` installs as.
pub(super) fn plugin_id(repository: &str, name: &str) -> String {
    format!("{PREFIX}{repository}/{name}")
}

/// Whether the package `id` came from a plugin repository.
pub(super) fn holds(id: &str) -> bool {
    id.starts_with(PREFIX)
}

impl Added {
    /// Every writer, including the CLI, must read the latest registry under a
    /// stable sibling lock. Do not hold it during Git or user approval.
    fn edit(
        own: &Path,
        change: impl FnOnce(&mut Self) -> Result<bool, String>,
    ) -> Result<(), String> {
        let lock = own.join("plugin-repositories.lock");
        let failed = |e: std::io::Error| format!("{}: {e}", lock.display());
        fs::create_dir_all(own).map_err(failed)?;
        let guard = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock)
            .map_err(failed)?;
        guard.lock().map_err(failed)?;
        let mut added = Self::read(own)?;
        if change(&mut added)? {
            added.write(own)?;
        }
        Ok(())
    }

    fn read(own: &Path) -> Result<Self, String> {
        let path = own.join(FILE);
        match fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
            },
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("cannot read {}: {error}", path.display())),
        }
    }

    fn write(&self, own: &Path) -> Result<(), String> {
        save(own, FILE, self)
    }

    fn remote(&self, id: &str) -> Result<&Remote, String> {
        (self.repository.get(id)).ok_or_else(|| {
            format!("the repository {id} is no longer added; `moonframe mod install {id}` adds it")
        })
    }
}

impl Remote {
    fn matches(&self, entry: &crate::packages::Entry) -> bool {
        self.url == entry.url && self.reference == entry.reference
    }

    fn check_installed(&self, list: &List, id: &str) -> Result<(), String> {
        if list
            .package
            .iter()
            .any(|(plugin, entry)| repository_of(plugin) == Some(id) && !self.matches(entry))
        {
            return Err(format!(
                "Installed plugins from {id} use a different source or ref. Remove them before changing repositories."
            ));
        }
        Ok(())
    }

    /// Where it is kept: apps that added the same one share it.
    fn kept(&self, cache: &Path) -> PathBuf {
        let mut name = Sha256::new();
        name.update(&self.url);
        name.update([0]);
        name.update(self.reference.as_deref().unwrap_or_default());
        let name = hex(&name.finalize()[..16]);
        cache.join(DIR).join(name)
    }
}

/// Holds the clone in `kept` alone, against every app that shares it, until
/// dropped.
fn hold(job: &Job<'_>, kept: &Path) -> Result<fs::File, String> {
    let path = kept.with_extension("lock");
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    let file = fs::File::create(&path).map_err(failed)?;
    loop {
        job.check()?;
        match file.try_lock() {
            Ok(()) => {
                clone::recover(kept)?;
                return Ok(file);
            },
            Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
            Err(fs::TryLockError::Error(error)) => return Err(failed(error)),
        }
    }
}

/// What a repository listed when it was last fetched: the commit, then its
/// list as it is there. One file, so they are always of one another.
struct Snapshot {
    commit: String,
    index: String,
    at: Option<SystemTime>,
}

impl Snapshot {
    fn path(kept: &Path) -> PathBuf {
        kept.join("snapshot")
    }

    fn read(kept: &Path) -> Option<Self> {
        let path = Self::path(kept);
        let text = fs::read_to_string(&path).ok()?;
        let (commit, index) = text.split_once('\n')?;
        Some(Self {
            commit: commit.to_owned(),
            index: index.to_owned(),
            at: path.metadata().and_then(|meta| meta.modified()).ok(),
        })
    }

    fn write(&self, kept: &Path) -> Result<(), String> {
        let failed = |error: std::io::Error| format!("{}: {error}", kept.display());
        let mut file = tempfile::NamedTempFile::new_in(kept).map_err(failed)?;
        write!(file, "{}\n{}", self.commit, self.index).map_err(failed)?;
        file.persist(Self::path(kept))
            .map_err(|error| failed(error.error))?;
        Ok(())
    }

    /// Fetched less than [`FRESH`] ago. A time to come is no such.
    fn fresh(&self) -> bool {
        (self.at)
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age < FRESH)
    }

    fn repository(
        &self,
        id: &str,
        remote: &Remote,
        kept: &Path,
        app: Option<&str>,
    ) -> Result<Repository, String> {
        let index = index::parse(&self.index)?;
        let name = index.name().unwrap_or(package_name(id)).to_owned();
        let origin = |folder: &str| Origin {
            repository: id.to_owned(),
            remote: remote.clone(),
            clone: clone::path(kept),
            commit: self.commit.clone(),
            folder: folder.to_owned(),
        };
        Ok(Repository {
            source: kept.to_owned(),
            id: id.to_owned(),
            name,
            plugins: index.listings(app, &origin),
            stale: !self.fresh(),
        })
    }
}

/// Fetches what `remote` holds now, and keeps its list, or one made of its
/// folders; `None` if no plugin is in them. Call it with the clone held
/// ([`hold`]). A list that can't be read leaves the one before.
fn fetch(job: &Job<'_>, remote: &Remote, kept: &Path) -> Result<Option<Snapshot>, String> {
    fs::create_dir_all(kept).map_err(|error| format!("{}: {error}", kept.display()))?;
    let clone = clone::path(kept);
    let commit = clone::fetch(job, &clone, &remote.url, remote.reference.as_deref())?;
    let same = Snapshot::read(kept).filter(|before| before.commit == commit);
    let index = match same {
        Some(before) => before.index,
        None => {
            let index = match clone::read(job, &clone, &commit, index::FILE, index::LARGEST as u64)?
            {
                Some(index) => Some(index),
                None => discover::list(job, &clone, &commit)?,
            };
            let Some(index) = index else {
                return Ok(None);
            };
            index
        },
    };
    index::parse(&index)?;
    let snapshot = Snapshot {
        commit,
        index,
        at: Some(SystemTime::now()),
    };
    // Also where nothing changed: it says when that was.
    snapshot.write(kept)?;
    Ok(Some(snapshot))
}

/// Adds the repository at `address`, anything `moonframe mod install` takes,
/// with what it lists for `app`, or for any app. `None`, with nothing added,
/// if it lists no plugins: it may be a plugin itself. One added before is
/// fetched again.
pub fn add(
    own: &Path,
    cache: &Path,
    address: &str,
    app: Option<&str>,
) -> Result<Option<Repository>, String> {
    let source = Source::parse(address)?;
    let remote = Remote {
        url: source.url,
        reference: source.reference,
    };
    let other = |added: &Added| {
        let before = added.repository.get(&source.id);
        before.is_some_and(|before| before.url != remote.url)
    };
    let taken = || {
        format!(
            "another repository is added as {}; remove it first",
            source.id
        )
    };
    if other(&Added::read(own)?) {
        return Err(taken());
    }
    let kept = remote.kept(cache);
    let job = Job::new(&|| false);
    let held = hold(&job, &kept)?;
    let was = kept.exists();
    let snapshot = match fetch(&job, &remote, &kept) {
        Ok(Some(snapshot)) => snapshot,
        none => {
            if !was {
                let _ = fs::remove_dir_all(&kept);
            }
            return match none {
                // Only a clone can tell what some name, such as the first
                // digits of a commit: a plugin's is made next, and says why
                // if it can't be found.
                Err(_) if remote.reference.is_some() => Ok(None),
                none => none.map(|_| None),
            };
        },
    };
    drop(held);
    let repository = snapshot.repository(&source.id, &remote, &kept, app)?;
    alone(own, || {
        Added::edit(own, |added| {
            if other(added) {
                return Err(taken());
            }
            remote.check_installed(&List::read(own)?, &source.id)?;
            added.repository.insert(source.id.clone(), remote.clone());
            Ok(true)
        })
    })?;
    Ok(Some(repository))
}

/// The repositories added in `own` with what they list for `app`, or for any
/// app, as last fetched: the network is not asked.
pub fn added(own: &Path, cache: &Path, app: Option<&str>) -> Result<Vec<Repository>, String> {
    let added = Added::read(own)?;
    let mut found: Vec<Repository> = (added.repository.iter())
        .map(|(id, remote)| {
            let kept = remote.kept(cache);
            Snapshot::read(&kept)
                .and_then(|snapshot| snapshot.repository(id, remote, &kept, app).ok())
                .unwrap_or_else(|| Repository {
                    source: kept,
                    id: id.clone(),
                    name: package_name(id).to_owned(),
                    plugins: Vec::new(),
                    stale: true,
                })
        })
        .collect();
    found.sort_by_key(|repository| repository.name.to_lowercase());
    Ok(found)
}

/// Register sources together, even offline. Plugins refreshes uncached
/// repositories when opened. Never change an existing source or pinned ref.
pub fn register(own: &Path, addresses: &[String], preview: bool) -> Result<(), String> {
    if addresses.is_empty() {
        return Ok(());
    }
    let merge = |added: &mut Added| {
        let installed = List::read(own)?;
        let mut changed = false;
        for address in addresses {
            let source = Source::parse(address)?;
            let remote = Remote {
                url: source.url,
                reference: source.reference,
            };
            remote.check_installed(&installed, &source.id)?;
            if let Some(existing) = added.repository.get(&source.id) {
                if existing != &remote {
                    return Err(format!(
                        "{} already has a different source or ref.",
                        source.id
                    ));
                }
                continue;
            }
            added.repository.insert(source.id, remote);
            changed = true;
        }
        Ok(changed)
    };
    if preview {
        return merge(&mut Added::read(own)?).map(drop);
    }
    alone(own, || Added::edit(own, merge))
}

/// Fetches the added repository `id` again.
pub fn refresh(
    own: &Path,
    cache: &Path,
    id: &str,
    app: Option<&str>,
) -> Result<Repository, String> {
    refresh_while(own, cache, id, app, &|| false)
}

/// Stops waiting for the clone and any Git subprocess when its consumer leaves.
pub fn refresh_while(
    own: &Path,
    cache: &Path,
    id: &str,
    app: Option<&str>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Repository, String> {
    let job = Job::new(cancelled);
    let added = Added::read(own)?;
    let remote = added.remote(id)?;
    let kept = remote.kept(cache);
    let _held = hold(&job, &kept)?;
    fetch(&job, remote, &kept)?
        .ok_or_else(|| format!("{id} holds no plugins any more"))?
        .repository(id, remote, &kept, app)
}

/// Takes the repository `id` out of the list. Its plugins that are installed
/// stay, and are updated no more.
pub fn remove(own: &Path, id: &str) -> Result<(), String> {
    alone(own, || {
        Added::edit(own, |added| {
            added.remote(id)?;
            added.repository.remove(id);
            Ok(true)
        })
    })
    // What is in the cache stays: another app may have added it too.
}

/// The plugin `query` names in the repositories added: its id, that without
/// what it starts with, or its name where only one has it.
pub(super) fn find(own: &Path, cache: &Path, query: &str) -> Result<Option<Listing>, String> {
    let mut named: Vec<Listing> = Vec::new();
    for listing in (added(own, cache, None)?.into_iter()).flat_map(|one| one.plugins) {
        let id = listing.id();
        if id == query || id.strip_prefix(PREFIX) == Some(query) {
            return Ok(Some(listing));
        }
        if package_name(&id) == query {
            named.push(listing);
        }
    }
    match named.as_slice() {
        [] | [_] => Ok(named.pop()),
        many => Err(format!(
            "`{query}` could be {}",
            (many.iter().map(Listing::id))
                .collect::<Vec<_>>()
                .join(" or ")
        )),
    }
}

/// Whether `query` can only mean a plugin of a repository added in `own`, not
/// the address of a package.
pub(super) fn names(own: &Path, query: &str) -> Result<bool, String> {
    let inside = |id: &String| {
        let rest = query.strip_prefix(PREFIX).unwrap_or(query);
        rest.strip_prefix(id.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
    };
    Ok(Source::parse(query).is_err() || Added::read(own)?.repository.keys().any(inside))
}

/// Installs the plugin at `origin` in `own` as `id`. Nobody reviewed it, so
/// `ask` is always asked, as for one added by its address.
pub(super) fn install(
    own: &Path,
    shipped: &[PathBuf],
    id: &str,
    origin: &Origin,
    ask: &dyn Fn(Vec<Ask>) -> bool,
    meets: &Meets,
) -> Result<(), String> {
    let writers = writers_over(own, shipped);
    install_approved(own, id, origin, &|contents| {
        plugins::agree(own, id, &writers, contents, true, ask, meets)
    })
    .map(drop)
}

/// [`install`], once `approve` allows it.
fn install_approved(
    own: &Path,
    id: &str,
    origin: &Origin,
    approve: Approve,
) -> Result<Contents, String> {
    alone(own, || {
        if Added::read(own)?.remote(&origin.repository)? != &origin.remote {
            return Err("The plugin source changed. Refresh Plugins and try again.".to_owned());
        }
        let version = RefCell::new(None);
        let entry = crate::packages::Entry {
            url: origin.remote.url.clone(),
            reference: origin.remote.reference.clone(),
            link: false,
            bundled: false,
            enabled: true,
        };
        let fetch = |_: &Path, incoming: &Path| {
            *version.borrow_mut() = Some(origin.fetch(incoming)?);
            Ok(())
        };
        let contents = put(own, id, &entry, &fetch, approve)?;
        if let Some(version) = version.take()
            && let Err(problem) = installed(own, id, version)
        {
            let _ = crate::packages::remove(own, id);
            return Err(problem);
        }
        Ok(contents)
    })
}

/// The commit each installed plugin of a repository is from, abbreviated.
pub(super) fn versions(own: &Path) -> BTreeMap<String, String> {
    let installed = Added::read(own).unwrap_or_default().installed;
    (installed.into_iter())
        .map(|(id, version)| (id, short(&version.commit)))
        .collect()
}

/// Keeps which version of `id` is installed, and forgets those of plugins
/// that no longer are.
fn installed(own: &Path, id: &str, version: Version) -> Result<(), String> {
    Added::edit(own, |added| {
        let list = List::read(own)?;
        added.installed.insert(id.to_owned(), version);
        added
            .installed
            .retain(|id, _| list.package.contains_key(id));
        Ok(true)
    })
}

impl Origin {
    /// Even reading a partial clone can launch a Git fetch. Hold the same
    /// cache lock as refresh until all requested files have arrived.
    fn tree(&self, checkout: Option<&Path>) -> Result<String, String> {
        let job = Job::new(&|| false);
        let kept = self
            .clone
            .parent()
            .ok_or("Missing catalog cache directory")?;
        let _held = hold(&job, kept)?;
        let tree = clone::tree(&job, &self.clone, &self.commit, &self.folder)?;
        if let Some(folder) = checkout {
            clone::checkout(&job, &self.clone, &tree, folder)?;
        }
        Ok(tree)
    }

    /// Puts its files in `folder`, which is not there yet.
    fn fetch(&self, folder: &Path) -> Result<Version, String> {
        let tree = self.tree(Some(folder))?;
        // Not a repository of its own. Without this, git run there, by the app
        // too, would find one around the user's folder, such as that of their
        // dotfiles, or one the plugin brings, whose settings run commands. It
        // names a place inside itself, a file: git never checks out a `.git`,
        // so no plugin can put anything there, and git stops at it.
        let git = folder.join(".git");
        fs::write(&git, "gitdir: .git/none\n")
            .map_err(|error| format!("{}: {error}", git.display()))?;
        Ok(Version {
            commit: self.commit.clone(),
            tree,
            files: digest(folder)?,
        })
    }
}

/// Fetches the repositories of the installed plugin `id`, or of all, and puts
/// the version listed now in the place of each that changed, once `approve`
/// allows it.
pub(crate) fn update(
    own: &Path,
    cache: &Path,
    id: Option<&str>,
    approve: Approve,
) -> Result<Vec<(String, Result<Updated, String>)>, String> {
    let list = List::read(own)?;
    let added = Added::read(own)?;
    let mut fetched: BTreeMap<String, Result<Repository, String>> = BTreeMap::new();
    let ids = (list.package.keys())
        .filter(|one| holds(one) && id.is_none_or(|id| id == one.as_str()))
        .cloned();
    Ok(ids
        .map(|id| {
            let from = repository_of(&id).unwrap_or(&id);
            let repository =
                (fetched.entry(from.to_owned())).or_insert_with(|| refresh(own, cache, from, None));
            let updated = match repository {
                Ok(repository) => {
                    let folder = list.package[&id].folder(own, &id);
                    let version = added.installed.get(&id);
                    alone(own, || {
                        let links = list.links_inside(&folder);
                        update_one(own, &id, &folder, repository, version, &links, approve)
                    })
                },
                Err(problem) => Err(problem.clone()),
            };
            (id, updated)
        })
        .collect())
}

fn update_one(
    own: &Path,
    id: &str,
    folder: &Path,
    repository: &Repository,
    version: Option<&Version>,
    links: &[PathBuf],
    approve: Approve,
) -> Result<Updated, String> {
    let listing = repository.plugins.iter().find(|one| one.id() == id);
    let origin = listing
        .and_then(|listing| listing.origin.as_ref())
        .ok_or_else(|| format!("{} no longer lists it", repository.id))?;
    let current = List::read(own)?;
    if !current
        .package
        .get(id)
        .is_some_and(|entry| origin.remote.matches(entry))
    {
        return Err(format!(
            "The update source or ref for {id} changed. Reinstall it to switch sources."
        ));
    }
    if version.is_some_and(|version| Ok(&version.tree) == origin.tree(None).as_ref())
        && folder.is_dir()
    {
        // What it may do is still asked about where that is unanswered.
        recheck(folder, package_name(id), false, approve)?;
        return Ok(Updated::Current(short(&origin.commit)));
    }
    // What the user, or an agent, changed there is not ours to replace.
    let untouched = || {
        let same = match version {
            Some(version) => digest(folder)? == version.files,
            None => false,
        };
        if same {
            return Ok(());
        }
        Err(
            "its files were changed here, so it stays as it is; remove it and install it again \
             for the new version"
                .to_owned(),
        )
    };
    if folder.is_dir() {
        untouched()?;
    }
    let failed = |error: std::io::Error| format!("{}: {error}", folder.display());
    // Beside the plugin's folder, which is a live layer: the new version
    // reaches it whole, and only once approved.
    let beside = |what: &str| folder.with_file_name(format!(".{what}-{}", std::process::id()));
    let (incoming, outgoing) = (beside("incoming"), beside("outgoing"));
    let _ = fs::remove_dir_all(&incoming);
    let _ = fs::remove_dir_all(&outgoing);
    let swapped = (|| {
        let version = origin.fetch(&incoming)?;
        let mut contents = Contents::read(&incoming, package_name(id))?;
        // Linked from inside it, they run as packages of their own.
        contents.add_links(&incoming, links)?;
        contents.placed(folder);
        if contents.app.is_some() {
            return Err("it is now a whole app, not a plugin".to_owned());
        }
        let pending = contents.prepare(approve)?;
        contents.build_providers(&incoming)?;
        let had = folder.is_dir();
        if had {
            // Again, as the answer may have taken a while.
            untouched()?;
        }
        pending.apply(|| {
            if had {
                fs::rename(folder, &outgoing).map_err(failed)?;
            }
            fs::rename(&incoming, folder).map_err(|error| {
                if had {
                    let _ = fs::rename(&outgoing, folder);
                }
                failed(error)
            })?;
            // Without it, the next update would take the new files for edits.
            if let Err(problem) = installed(own, id, version.clone()) {
                if fs::rename(folder, &incoming).is_ok() && had {
                    let _ = fs::rename(&outgoing, folder);
                }
                return Err(problem);
            }
            Ok(version)
        })
    })();
    let _ = fs::remove_dir_all(&incoming);
    let now = swapped?;
    let _ = fs::remove_dir_all(&outgoing);
    let (from, to) = (
        version.map_or_else(|| "?".to_owned(), |version| short(&version.commit)),
        short(&now.commit),
    );
    Ok(Updated::Moved { from, to })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
