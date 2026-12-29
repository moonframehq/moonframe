//! Newer versions of the plugins installed: which there are, putting one in
//! place, and going back to the one before.
//!
//! A plugin that came with the app is newer once the app ships another copy;
//! one from the reviewed list, once the list names another commit. One added
//! by its address is looked at only when the user asks, as its repository may
//! want a key or a password, and nobody reviewed what it holds now.
//!
//! The version replaced is kept, with any edits made to it, in
//! `packages/.before/<id>`: outside every layer, so nothing of it runs.

use {
    super::{
        super::{
            App, Contents, DIR, Entry, List, consent,
            git::{checkout, git, head},
            manifest, replaced, repositories,
            source::package_name,
            writers_over,
        },
        Ask, DECLINED, Listing, alone, asks,
        bundled::{copy, digest},
    },
    kept::{Kept, Record, Version},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::{Path, PathBuf},
    },
};

mod kept;

/// Where the versions replaced are, in [`DIR`].
const BEFORE: &str = ".before";

/// What is known of the versions of the plugins installed, by their ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Versions {
    /// Newer ones are put in place without a click, where they ask for
    /// nothing more.
    pub automatic: bool,
    /// What each installed one calls its version, if it says.
    pub here: BTreeMap<String, String>,
    pub newer: BTreeMap<String, Newer>,
    /// The ones added by their address, which are looked at only when asked.
    pub by_address: BTreeSet<String>,
    /// The ones with a version to go back to, and what it calls itself.
    pub before: BTreeMap<String, Option<String>>,
}

/// A version of a plugin that is not the one installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newer {
    pub version: Option<String>,
    /// What is new in it, in its author's words.
    pub news: Option<String>,
    /// The Moonframe it needs, where this one is older.
    pub needs: Option<String>,
    /// The installed one was changed since, or may have been.
    pub edited: bool,
    /// The user went back from this very version.
    pub left: bool,
    /// Which version it is: a commit, or the digest of a shipped copy.
    is: String,
}

impl Newer {
    /// One for a test of what is said of it.
    #[doc(hidden)]
    pub fn sample(version: &str, news: &str) -> Self {
        Self {
            version: Some(version.to_owned()),
            news: Some(news.to_owned()),
            needs: None,
            edited: false,
            left: false,
            is: String::new(),
        }
    }
}

/// Whether `own` holds a package of which there could be a newer version.
pub fn any_copied(own: &Path) -> Result<bool, String> {
    let list = List::read(own)?;
    Ok((list.package.iter()).any(|(id, entry)| !entry.link && !entry.only_off(own, id)))
}

/// Reads the versions of what is installed in `own`, against `listings`, the
/// reviewed plugins and the ones the app ships.
pub fn versions(own: &Path, listings: &[Listing]) -> Result<Versions, String> {
    let record = Record::read(own)?;
    let mut found = Versions {
        automatic: !record.ask,
        ..Versions::default()
    };
    for (id, entry) in &List::read(own)?.package {
        let folder = entry.folder(own, id);
        if entry.link || !folder.is_dir() || !matches!(App::read(&folder), Ok(None)) {
            continue;
        }
        let version = version_of(&folder);
        if let Some(version) = &version {
            found.here.insert(id.clone(), version.clone());
        }
        // Those of a plugin repository have an updater of their own.
        if repositories::holds(id) {
            continue;
        }
        if !entry.bundled && !follows_list(entry, record.of(id)) {
            found.by_address.insert(id.clone());
        }
        let before = before(own, id);
        if before.is_dir() {
            found.before.insert(id.clone(), version_of(&before));
        }
        let Some(listing) = (listings.iter()).find(|listing| listing.id().eq_ignore_ascii_case(id))
        else {
            continue;
        };
        match newer(entry, &folder, version.as_deref(), listing, record.of(id)) {
            Ok(Some(newer)) => {
                found.newer.insert(id.clone(), newer);
            },
            Ok(None) => {},
            // One that can't be told leaves the others.
            Err(problem) => tracing::warn!("{id}: cannot look for a newer version: {problem}"),
        }
    }
    Ok(found)
}

fn newer(
    entry: &Entry,
    folder: &Path,
    version: Option<&str>,
    listing: &Listing,
    kept: Option<&Kept>,
) -> Result<Option<Newer>, String> {
    // Added by its address, it follows that, whatever the list says.
    if entry.bundled != listing.is_bundled() || (!entry.bundled && !follows_list(entry, kept)) {
        return Ok(None);
    }
    let is = match &listing.bundled {
        Some(source) => {
            let copied = tempfile::tempdir().map_err(|error| error.to_string())?;
            copy(source, copied.path())?;
            digest(copied.path())?
        },
        None => listing.commit.clone(),
    };
    let here = files(entry, folder)?;
    // The list installs a commit, and pins it.
    let same = if entry.bundled {
        here == is
    } else {
        entry.reference.as_ref() == Some(&is)
    };
    if same {
        return Ok(None);
    }
    // An older copy of the app, or of the list.
    if let (Some(offered), Some(version)) = (&listing.version, version)
        && manifest::newer(version, offered)
    {
        return Ok(None);
    }
    Ok(Some(Newer {
        version: listing.version.clone(),
        news: listing.news.clone(),
        needs: listing
            .moonframe
            .clone()
            .filter(|needs| !manifest::runs(needs)),
        edited: kept.is_none_or(|kept| kept.installed.files != here),
        left: kept.is_some_and(|kept| kept.left.as_ref() == Some(&is)),
        is,
    }))
}

/// Whether a clone came from the reviewed list, which installs a commit. One
/// from before versions were kept does not say: at a commit, it is taken for
/// one, and counts as changed, so the user is asked about its first update.
fn follows_list(entry: &Entry, kept: Option<&Kept>) -> bool {
    match kept.filter(|kept| !kept.installed.files.is_empty()) {
        Some(kept) => kept.reviewed,
        None => (entry.reference.as_deref()).is_some_and(|reference| {
            reference.len() == 40 && reference.bytes().all(|byte| byte.is_ascii_hexdigit())
        }),
    }
}

/// A digest of the files of the plugin in `folder`. Not what git says of a
/// clone: a plugin allowed to write there could name programs in its
/// `.git/config`, which git would run.
fn files(entry: &Entry, folder: &Path) -> Result<String, String> {
    if entry.bundled {
        digest(folder)
    } else {
        repositories::digest(folder)
    }
}

fn version_of(folder: &Path) -> Option<String> {
    manifest::plugin(folder).ok()??.version
}

fn before(own: &Path, id: &str) -> PathBuf {
    own.join(DIR).join(BEFORE).join(id)
}

/// Puts the version `listing` names in place of the one installed in `own`.
/// `ask` is given what it asks to do that the one installed does not, and
/// answers whether it may; nothing is asked where that is nothing.
pub fn update(
    own: &Path,
    shipped: &[PathBuf],
    listing: &Listing,
    ask: &dyn Fn(Vec<Ask>) -> bool,
) -> Result<(), String> {
    put(own, shipped, listing, false, ask)
}

/// [`update`]; `untouched` declines it where the files installed are no
/// longer as they were, as someone may write there while it is fetched.
fn put(
    own: &Path,
    shipped: &[PathBuf],
    listing: &Listing,
    untouched: bool,
    ask: &dyn Fn(Vec<Ask>) -> bool,
) -> Result<(), String> {
    alone(own, || {
        let mut list = List::read(own)?;
        // As it was installed: GitHub takes a name in any case.
        let id = (list.package.keys())
            .find(|id| id.eq_ignore_ascii_case(&listing.id()))
            .cloned()
            .unwrap_or_else(|| listing.id());
        let change = Change {
            untouched,
            ..Change::of(own, shipped, &list, &id)?
        };
        if change.entry.bundled != listing.is_bundled() {
            return Err("it did not come from there".to_owned());
        }
        if let Some(needs) = listing
            .moonframe
            .as_ref()
            .filter(|needs| !manifest::runs(needs))
        {
            return Err(manifest::too_old(needs));
        }
        let incoming = Incoming::new(own)?;
        match &listing.bundled {
            Some(source) => copy(source, &incoming.0)?,
            None => {
                listing.check()?;
                clone(&change.entry.url, Some(&listing.commit), &incoming.0)?;
            },
        }
        let commit = (!listing.is_bundled()).then(|| listing.commit.clone());
        change.swap(&incoming.0, Asks::New, ask, || {
            let reviewed = !listing.is_bundled();
            change.save(&mut list, commit, || {
                note(own, &id, reviewed, Was::Replaced)
            })
        })
    })
}

/// Fetches the plugin `id`, added by its address, again; false where that is
/// what is installed. Nobody reviewed it, so `ask` is always asked, with all
/// it asks to do.
pub fn update_address(
    own: &Path,
    shipped: &[PathBuf],
    id: &str,
    ask: &dyn Fn(Vec<Ask>) -> bool,
) -> Result<bool, String> {
    alone(own, || {
        let list = List::read(own)?;
        let change = Change::of(own, shipped, &list, id)?;
        if change.entry.bundled {
            return Err("it comes with the app".to_owned());
        }
        // Its address is that of all the plugins there.
        if repositories::holds(id) {
            return Err("`moonframe mod update` updates it, with its repository".to_owned());
        }
        let incoming = Incoming::new(own)?;
        let entry = &change.entry;
        clone(&entry.url, entry.reference.as_deref(), &incoming.0)?;
        // The commit as well: one may only let a script run.
        let known = Record::read(own)?;
        let commit = known.of(id).and_then(|kept| kept.installed.commit.clone());
        if commit == Some(head(&incoming.0)?)
            && files(entry, &change.folder)? == files(entry, &incoming.0)?
        {
            return Ok(false);
        }
        change.swap(&incoming.0, Asks::All, ask, || {
            note(own, id, false, Was::Replaced)
        })?;
        Ok(true)
    })
}

/// Puts the version before back in place of the plugin `id`, and keeps the
/// one there was: going back again returns to it. That one is not put in
/// place by itself any more.
pub fn go_back(
    own: &Path,
    shipped: &[PathBuf],
    id: &str,
    ask: &dyn Fn(Vec<Ask>) -> bool,
) -> Result<(), String> {
    alone(own, || {
        let mut list = List::read(own)?;
        let change = Change::of(own, shipped, &list, id)?;
        let before = before(own, id);
        if !before.is_dir() {
            return Err("there is no version to go back to".to_owned());
        }
        let mut record = Record::read(own)?;
        let left = record.of(id).cloned().unwrap_or_default();
        change.swap(&before, Asks::New, ask, || {
            let commit = match &left.before.commit {
                _ if !left.reviewed => None,
                None => Some(head(&change.folder)?),
                known => known.clone(),
            };
            change.save(&mut list, commit, || {
                // Not told by its files, which may hold edits: those still
                // count as edits once back.
                record.plugin.insert(id.to_owned(), Kept {
                    left: Some(left.installed.is().to_owned()),
                    reviewed: left.reviewed,
                    told: None,
                    installed: left.before,
                    before: left.installed,
                });
                record.write(own)
            })
        })
    })
}

/// What [`update_all`] did, by the plugins' titles.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Updated {
    pub updated: Vec<String>,
    /// With a newer version that waits for the user, said once of each.
    pub waiting: Vec<String>,
    /// One that the app ships could not be put in place, such as while
    /// another plugin was being changed: worth another try.
    pub retry: bool,
}

/// Puts every newer version in place that asks for nothing more, where the
/// user lets it: not over their edits, nor one they went back from.
pub fn update_all(
    own: &Path,
    shipped: &[PathBuf],
    listings: &[Listing],
) -> Result<Updated, String> {
    let versions = versions(own, listings)?;
    let mut done = Updated::default();
    for (id, newer) in &versions.newer {
        let Some(listing) = (listings.iter()).find(|listing| listing.id().eq_ignore_ascii_case(id))
        else {
            continue;
        };
        if newer.left || newer.needs.is_some() {
            continue;
        }
        if versions.automatic && !newer.edited {
            match put(own, shipped, listing, true, &|_| false) {
                Ok(()) => {
                    done.updated.push(listing.title.clone());
                    continue;
                },
                Err(problem) if problem == DECLINED => {},
                Err(problem) => {
                    tracing::warn!("{id}: cannot update: {problem}");
                    done.retry |= listing.is_bundled();
                    continue;
                },
            }
        }
        if tell(own, id, &newer.is)? {
            done.waiting.push(listing.title.clone());
        }
    }
    Ok(done)
}

/// Whether newer versions are put in place without a click.
pub fn set_automatic(own: &Path, on: bool) -> Result<(), String> {
    alone(own, || {
        let mut record = Record::read(own)?;
        record.ask = !on;
        record.write(own)
    })
}

/// Whether the user is still to hear that the plugin `id` has the version
/// `is`; from then on, not.
fn tell(own: &Path, id: &str, is: &str) -> Result<bool, String> {
    alone(own, || {
        let mut record = Record::read(own)?;
        let kept = record.plugin.entry(id.to_owned()).or_default();
        if kept.told.as_deref() == Some(is) {
            return Ok(false);
        }
        kept.told = Some(is.to_owned());
        record.write(own)?;
        Ok(true)
    })
}

/// What became of the version of a plugin that another took the place of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Was {
    /// It is the one to go back to now.
    Replaced,
    /// It is gone, or there was none.
    Gone,
}

/// Keeps which version of `id` was just installed, so a change made to its
/// files shows.
fn note(own: &Path, id: &str, reviewed: bool, was: Was) -> Result<(), String> {
    let list = List::read(own)?;
    let Some(entry) = list.package.get(id) else {
        return Err(format!("no package `{id}`"));
    };
    let folder = entry.folder(own, id);
    let commit = (!entry.bundled).then(|| head(&folder)).transpose()?;
    let installed = Version {
        files: files(entry, &folder)?,
        commit,
    };
    let mut record = Record::read(own)?;
    let kept = record.of(id).cloned().unwrap_or_default();
    record.plugin.insert(id.to_owned(), Kept {
        installed,
        before: match was {
            Was::Replaced => kept.installed,
            Was::Gone => kept.before,
        },
        left: None,
        reviewed,
        told: None,
    });
    record.write(own)
}

/// [`note`], of a plugin just installed or updated: it is there all the same
/// where this fails, and then counts as changed.
pub(in super::super) fn installed(own: &Path, id: &str, reviewed: bool) {
    if let Err(problem) = note(own, id, reviewed, Was::Gone) {
        tracing::warn!("{id}: cannot keep its version: {problem}");
    }
}

/// Forgets the plugin `id`, and the version before it.
pub(in super::super) fn forget(own: &Path, id: &str) -> Result<(), String> {
    let before = before(own, id);
    if before.is_dir() {
        fs::remove_dir_all(&before).map_err(|error| format!("{}: {error}", before.display()))?;
    }
    let mut record = Record::read(own)?;
    if record.plugin.remove(id).is_none() {
        return Ok(());
    }
    record.write(own)
}

fn clone(url: &str, reference: Option<&str>, to: &Path) -> Result<(), String> {
    let within = to.parent().unwrap_or(to);
    let folder = to.display().to_string();
    git(within, &["clone", "--quiet", "--", url, &folder])?;
    match reference {
        Some(_) => checkout(to, reference),
        None => Ok(()),
    }
}

/// Where a new version is made ready: beside the packages, outside every
/// layer. What is left of it goes with this.
struct Incoming(PathBuf);

impl Incoming {
    fn new(own: &Path) -> Result<Self, String> {
        let packages = own.join(DIR);
        fs::create_dir_all(&packages)
            .map_err(|error| format!("{}: {error}", packages.display()))?;
        let folder = packages.join(format!(".incoming-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Ok(Self(folder))
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What the user is asked about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asks {
    /// What the installed version does not do.
    New,
    /// Everything, also where that is nothing.
    All,
}

/// An installed plugin whose version changes.
struct Change<'a> {
    own: &'a Path,
    id: &'a str,
    entry: Entry,
    folder: PathBuf,
    writers: Vec<String>,
    /// The folders inside it that are linked as packages of their own: they
    /// run too, so what a version puts there is asked about with it.
    links: Vec<PathBuf>,
    /// Not over files changed since they were installed.
    untouched: bool,
}

impl<'a> Change<'a> {
    fn of(own: &'a Path, shipped: &[PathBuf], list: &List, id: &'a str) -> Result<Self, String> {
        let entry = (list.package.get(id))
            .filter(|entry| !entry.link)
            .ok_or_else(|| format!("no copy of `{id}` is installed"))?;
        let folder = entry.folder(own, id);
        if !folder.is_dir() {
            return Err(format!("{} is missing", folder.display()));
        }
        Ok(Self {
            own,
            id,
            entry: entry.clone(),
            links: list.links_inside(&folder),
            folder,
            writers: writers_over(own, shipped),
            untouched: false,
        })
    }

    /// What the version in `folder` holds, at the plugin's place.
    fn read(&self, folder: &Path) -> Result<Contents, String> {
        let name = package_name(self.id);
        let mut contents = if self.entry.bundled {
            Contents::read_bundled(folder, name)
        } else {
            Contents::read(folder, name)
        }?;
        contents.add_links(folder, &self.links)?;
        contents.placed(&self.folder);
        Ok(contents)
    }

    /// Puts the version in `incoming` in place, and the one there in
    /// `.before`, once `ask` allows what it does. Where `save`, which keeps
    /// that it was done, fails, all is put back.
    fn swap(
        &self,
        incoming: &Path,
        which: Asks,
        ask: &dyn Fn(Vec<Ask>) -> bool,
        save: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut contents = self.read(incoming)?;
        if contents.app.is_some() {
            return Err("it is a whole app now, not a plugin".to_owned());
        }
        let mut lines = asks(&contents, &self.writers);
        // What the app brought since the user was last asked about it.
        let unasked = replaced::unasked(&contents, self.own, &self.writers)?;
        if which == Asks::New && unasked.is_empty() {
            let had = self.allowed();
            lines.retain(|line| !had.contains(line));
        }
        let asked = which == Asks::All || !lines.is_empty();
        if asked && !ask(lines) {
            return Err(DECLINED.to_owned());
        }
        if !self.entry.bundled {
            contents.build_providers(incoming)?;
        }
        if self.untouched && !self.as_installed() {
            return Err(DECLINED.to_owned());
        }
        let pending = contents.prepare(&|approved| {
            replaced::keep(approved, self.own, &self.writers)?;
            // Not asked, what has no answer yet stays off.
            consent::choose(approved, self.own, asked, &mut |_, _, _| Ok(false))
        })?;
        pending.apply(|| {
            let placed = self.place(incoming)?;
            if let Err(problem) = save() {
                placed.undo();
                return Err(problem);
            }
            placed.done();
            Ok(())
        })
    }

    /// Keeps the `commit` installed now in `list`, if it is pinned to one,
    /// then has `note` keep the rest. Where that fails, the list is as it was.
    fn save(
        &self,
        list: &mut List,
        commit: Option<String>,
        note: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        if commit.is_none() {
            return note();
        }
        let entry = Entry {
            reference: commit,
            ..self.entry.clone()
        };
        list.package.insert(self.id.to_owned(), entry);
        list.write(self.own)?;
        note().inspect_err(|_| {
            (list.package).insert(self.id.to_owned(), self.entry.clone());
            if let Err(problem) = list.write(self.own) {
                tracing::warn!("{}: cannot take its update back: {problem}", self.id);
            }
        })
    }

    /// What the installed version was allowed, a line each: nothing where its
    /// files are not as they were installed.
    fn allowed(&self) -> Vec<Ask> {
        (self
            .as_installed()
            .then(|| self.read(&self.folder).ok())
            .flatten())
        .map_or_else(Vec::new, |contents| asks(&contents, &self.writers))
    }

    /// Whether its files are the ones that were installed.
    fn as_installed(&self) -> bool {
        let Ok(here) = files(&self.entry, &self.folder) else {
            return false;
        };
        Record::read(self.own).is_ok_and(|record| {
            (record.of(self.id)).is_some_and(|kept| kept.installed.files == here)
        })
    }

    /// Whole folders are renamed, so the layer never holds half a version.
    fn place(&self, incoming: &Path) -> Result<Placed, String> {
        let failed = |error: std::io::Error| format!("{}: {error}", self.folder.display());
        let packages = self.own.join(DIR);
        // The one before that, until this change is done: any step that fails
        // puts all back, so no version is ever lost.
        let oldest = packages.join(format!(".outgoing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&oldest);
        let before = before(self.own, self.id);
        if let Some(parent) = before.parent() {
            fs::create_dir_all(parent).map_err(failed)?;
        }
        let had = before.is_dir();
        if had {
            fs::rename(&before, &oldest).map_err(failed)?;
        }
        let restore = |error| {
            if had {
                let _ = fs::rename(&oldest, &before);
            }
            failed(error)
        };
        // Going back, the one before is the one to put in place.
        let from = if incoming == before {
            oldest.clone()
        } else {
            incoming.to_owned()
        };
        fs::rename(&self.folder, &before).map_err(restore)?;
        if let Err(error) = fs::rename(&from, &self.folder) {
            let _ = fs::rename(&before, &self.folder);
            return Err(restore(error));
        }
        Ok(Placed {
            folder: self.folder.clone(),
            before,
            from,
            oldest: had.then_some(oldest),
        })
    }
}

/// A version just put in place, until that is kept.
struct Placed {
    folder: PathBuf,
    before: PathBuf,
    /// Where it was made ready.
    from: PathBuf,
    /// Where what was in `before` is, if anything was.
    oldest: Option<PathBuf>,
}

impl Placed {
    fn done(self) {
        if let Some(oldest) = self.oldest {
            let _ = fs::remove_dir_all(oldest);
        }
    }

    /// Puts every folder back where it was.
    fn undo(self) {
        let back = fs::rename(&self.folder, &self.from)
            .and_then(|()| fs::rename(&self.before, &self.folder))
            .and_then(|()| match &self.oldest {
                Some(oldest) => fs::rename(oldest, &self.before),
                None => Ok(()),
            });
        if let Err(error) = back {
            tracing::warn!("{}: cannot put back: {error}", self.folder.display());
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
