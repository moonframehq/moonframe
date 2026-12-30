//! What the Plugins window shows and does: the reviewed list of plugins on
//! moonframe.dev, and installing, removing and turning on or off the ones
//! made for an app. A plugin is a package; the list only says which commit
//! of its repository was looked at, and what it is for.
//!
//! Everything here blocks, on the network, git or the disk: call it off the
//! main thread.

use {
    super::{
        App, Contents, List, beside,
        contents::Asking,
        manifest, needs, printable,
        repositories::{self, Origin},
        source::package_name,
    },
    moonframe_core::Miniature,
    serde::{Deserialize, Deserializer},
    std::{
        collections::{BTreeMap, BTreeSet},
        env, fs,
        path::{Path, PathBuf},
        sync::{Mutex, PoisonError},
    },
};

// keep-sorted start
mod ask;
mod bundled;
mod icon;
mod loaded;
mod made;
mod managed;
mod on;
mod removal;
mod rivals;
mod rules;
mod updates;
// keep-sorted end

pub(crate) use on::{layers, named, turn};
pub use {
    ask::Ask,
    bundled::bundled,
    icon::OwnIcon,
    loaded::{Loaded, Print, Source, Stamp},
    made::{Kind, Made},
    managed::{Agreed, Managed, Parts, managed, package_asks, pick},
    on::{installed_with, set_enabled_with},
    removal::Removal,
    rivals::{Meets, Rival, rivals},
    updates::{
        Newer, Updated, Versions, any_copied, go_back, set_automatic, update, update_address,
        update_all, versions,
    },
};
pub(super) use {
    ask::asks,
    bundled::{refresh, title_case},
    on::id as shipped_id,
    updates::{forget, installed as noted},
};

/// Where the reviewed list is published: `website/site/plugins.json`.
const LIST: &str = "https://moonframe.dev/plugins.json";
/// A list file to read instead, for an author trying an entry before
/// sending it.
const LIST_FILE: &str = "MOONFRAME_PLUGINS";
/// The most the list may hold, in bytes, icons and all.
#[cfg(feature = "updates")]
const LARGEST: u64 = 4 * 1024 * 1024;

/// The most plugins shown from the list: each is a row to lay out.
pub(super) const MOST: usize = 500;

/// The most characters of a plugin's title, and of its description or what
/// it reaches.
const TITLE: usize = 40;
const WORDS: usize = 160;
/// The most characters of what is new in a version.
const NEWS: usize = 300;

/// Whether `text` is plain words of at most `most` characters, safe to show.
fn fits(text: &str, most: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= most && printable(text) == text
}

/// A plugin on the reviewed list.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Listing {
    /// Its GitHub repository, `owner/repo`.
    repository: String,
    /// The commit that was reviewed, in full: what installs.
    commit: String,
    /// The apps it is for, by the `name` in their `moonframe.toml`
    /// (`moonframe`, the starter).
    apps: Vec<String>,
    pub title: String,
    pub description: String,
    /// What it reaches beyond the app's window, in a few words; none if it
    /// only draws and talks to what the app has. The user is asked about
    /// what the package really holds, whatever this says.
    #[serde(default)]
    pub access: Option<String>,
    /// Its version, what is new in it, and the oldest Moonframe it works
    /// with, as its `moonframe.toml` at that commit has them.
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub news: Option<String>,
    #[serde(default)]
    pub moonframe: Option<String>,
    /// The permissions it asks for, by name, as its `moonframe.toml` has
    /// them: one unknown here is a later Moonframe's (see [`Self::needs`]).
    #[serde(default)]
    pub(super) permissions: Vec<String>,
    /// The oldest version of the apps it is for, by their names.
    #[serde(default)]
    pub(super) needs: needs::Apps,
    /// The icon it brings, and its view in miniature for one that brings
    /// none, both made at the review. What this app cannot read is as good
    /// as none: a later Moonframe may have written it.
    #[serde(default, deserialize_with = "own_icon")]
    pub icon: Option<OwnIcon>,
    #[serde(default, deserialize_with = "miniature")]
    pub miniature: Option<Miniature>,
    /// When set, this listing is a plugin shipped with the app at this folder
    /// (not a GitHub repository); `repository` holds its plain plugin name.
    #[serde(skip)]
    bundled: Option<PathBuf>,
    /// When set, it is one of a repository the user added, not of the
    /// reviewed list; `repository` holds its plain name.
    #[serde(skip)]
    pub(super) origin: Option<Origin>,
}

fn own_icon<'de, D: Deserializer<'de>>(from: D) -> Result<Option<OwnIcon>, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(value.as_str().and_then(|text| OwnIcon::parse(text).ok()))
}

fn miniature<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Miniature>, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).ok().filter(Miniature::sound))
}

impl Listing {
    pub(super) fn from_bundled(
        name: String,
        folder: PathBuf,
        title: String,
        description: String,
        access: Option<String>,
        icon: Option<OwnIcon>,
        miniature: Option<Miniature>,
    ) -> Self {
        Self {
            repository: name,
            commit: String::new(),
            apps: Vec::new(),
            title,
            description,
            access,
            version: None,
            news: None,
            moonframe: None,
            permissions: Vec::new(),
            needs: needs::Apps::new(),
            icon,
            miniature,
            bundled: Some(folder),
            origin: None,
        }
    }

    /// One a plugin repository lists; none where its words can't be shown.
    pub(super) fn from_repository(
        origin: Origin,
        entry: repositories::Entry,
    ) -> Result<Self, &'static str> {
        let name = entry.name().to_owned();
        let title = entry.title.unwrap_or_else(|| title_case(&name));
        let description = entry.description.unwrap_or_default();
        if !fits(&title, TITLE) {
            return Err("`title` must be 1 to 40 plain characters");
        }
        if !description.is_empty() && !fits(&description, WORDS) {
            return Err("`description` must be up to 160 plain characters");
        }
        if (entry.access.as_deref()).is_some_and(|text| !fits(text, WORDS)) {
            return Err("`access` must be 1 to 160 plain characters");
        }
        Ok(Self {
            repository: name,
            commit: String::new(),
            apps: Vec::new(),
            title,
            description,
            access: entry.access,
            icon: entry.icon.and_then(|text| OwnIcon::parse(&text).ok()),
            miniature: (entry.miniature)
                .and_then(|value| serde_json::from_value(value).ok())
                .filter(Miniature::sound),
            version: None,
            news: None,
            moonframe: entry.moonframe,
            permissions: entry.permissions,
            needs: entry.needs,
            bundled: None,
            origin: Some(origin),
        })
    }

    /// The id it installs as.
    pub fn id(&self) -> String {
        if let Some(origin) = &self.origin {
            repositories::plugin_id(&origin.repository, &self.repository)
        } else if self.bundled.is_some() {
            format!("bundled/{}", self.repository)
        } else {
            format!("github.com/{}", self.repository.trim_end_matches(".git"))
        }
    }

    /// Its GitHub repository, for people; `None` for a plugin shipped with the
    /// app, or one of a repository the user added.
    pub fn repository(&self) -> Option<&str> {
        (self.bundled.is_none() && self.origin.is_none()).then_some(self.repository.as_str())
    }

    /// The repository the user added that lists it, which nobody reviewed.
    pub fn unreviewed(&self) -> Option<&str> {
        self.origin
            .as_ref()
            .map(|origin| origin.repository.as_str())
    }

    /// Whether this listing is shipped inside the app.
    pub fn is_bundled(&self) -> bool {
        self.bundled.is_some()
    }

    /// What it is made of, for one shipped with the app; not for the main
    /// thread.
    pub fn made(&self) -> Option<Made> {
        self.bundled.as_deref().map(Made::of)
    }

    /// What it needs that this app is too old for: `Simple 1.12.0`, or `a
    /// newer Moonframe` where it asks for a permission unknown here. It is
    /// then shown, but never offered to install.
    pub fn needs(&self) -> Option<String> {
        needs::all_unmet(self.moonframe.as_deref(), &self.needs, &self.permissions)
    }

    /// [`Self::needs`] in words for the user, with what to do about it.
    pub fn too_new(&self) -> Option<String> {
        self.needs().as_deref().map(needs::told)
    }

    /// Why it cannot be offered, if it cannot.
    fn check(&self) -> Result<(), &'static str> {
        if !crate::update::valid_repo(&self.repository) {
            Err("`repository` is not a GitHub owner/repo")
        } else if self.commit.len() != 40
            || !self
                .commit
                .bytes()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        {
            Err("`commit` is not a full commit hash")
        } else if self.apps.is_empty() {
            Err("`apps` names no app")
        } else if !fits(&self.title, TITLE) {
            Err("`title` must be 1 to 40 plain characters")
        } else if !fits(&self.description, WORDS) {
            Err("`description` must be 1 to 160 plain characters")
        } else if self
            .access
            .as_deref()
            .is_some_and(|text| !fits(text, WORDS))
        {
            Err("`access` must be 1 to 160 plain characters")
        } else if [&self.version, &self.moonframe]
            .into_iter()
            .flatten()
            .chain(self.needs.values())
            .any(|version| !manifest::is_version(version))
        {
            Err("`version`, `moonframe` and `needs` must be versions such as 1.2.0")
        } else if self.needs.keys().any(|app| !manifest::valid_name(app)) {
            Err("`needs` names an app as its `moonframe.toml` does, such as simple")
        } else if self.news.as_deref().is_some_and(|text| !fits(text, NEWS)) {
            Err("`news` must be 1 to 300 plain characters")
        } else {
            Ok(())
        }
    }
}

/// The plugins in `text`, a list, made for `app`, by title. One entry that
/// cannot be read is left out, not the whole list: a later Moonframe may
/// write what this one does not know.
fn parse(text: &str, app: &str) -> Result<Vec<Listing>, String> {
    #[derive(Deserialize)]
    struct File {
        plugins: Vec<serde_json::Value>,
    }
    let file: File =
        serde_json::from_str(text).map_err(|error| format!("cannot read the list: {error}"))?;
    let mut seen = BTreeSet::new();
    let mut found: Vec<Listing> = file
        .plugins
        .into_iter()
        .filter_map(|entry| {
            let listing = serde_json::from_value::<Listing>(entry)
                .map_err(|error| error.to_string())
                .and_then(|listing| listing.check().map(|()| listing).map_err(str::to_owned))
                .inspect_err(|problem| tracing::warn!("a listed plugin is left out: {problem}"))
                .ok()?;
            let ours = listing.apps.iter().any(|name| name == app);
            (ours && seen.insert(listing.id().to_lowercase())).then_some(listing)
        })
        .take(MOST)
        .collect();
    found.sort_by_key(|listing| listing.title.to_lowercase());
    Ok(found)
}

/// The list the user names instead of the published one, if they do.
pub fn list_file() -> Option<PathBuf> {
    env::var_os(LIST_FILE).map(PathBuf::from)
}

/// The reviewed plugins made for `app`, from `file` or the published list.
pub fn listed(app: &str, file: Option<&Path>) -> Result<Vec<Listing>, String> {
    let text = match file {
        Some(file) => {
            fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?
        },
        None => download()?,
    };
    parse(&text, app)
}

#[cfg(feature = "updates")]
fn download() -> Result<String, String> {
    crate::update::text(LIST, LARGEST)
        .map_err(|error| format!("cannot reach moonframe.dev: {error}"))
}

#[cfg(not(feature = "updates"))]
fn download() -> Result<String, String> {
    Err(format!("this build cannot download {LIST}"))
}

/// A package installed in an app, apart from the app itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub id: String,
    /// The last part of its id.
    pub name: String,
    /// Where it is, as the app's layers name it.
    pub folder: PathBuf,
    pub enabled: bool,
    /// A folder of the user's, used in place.
    pub link: bool,
    /// The app requires it, so it is not the user's to take away here.
    pub needed: bool,
    /// The app ships it turned on, and it runs from there: the user turns
    /// it off, and there is nothing to remove.
    pub shipped_on: bool,
    /// Agents use its tools without asking, as the user said.
    pub unasked: bool,
    /// Why it does not load, if it does not.
    pub problem: Option<String>,
    /// The mods it brings, by the names they run under.
    pub mods: Vec<String>,
    /// The icon it brings, if it does and it can be drawn.
    pub icon: Option<OwnIcon>,
}

/// What is installed in `own`, the app's own folder, by name.
pub fn installed(own: &Path) -> Result<Vec<Plugin>, String> {
    let needed = needed(own)?;
    let unasked = super::unasked::read_or_none(own);
    let mut plugins: Vec<Plugin> = super::installed(own)?
        .into_iter()
        .filter(|package| !matches!(&package.contents, Ok(contents) if contents.app.is_some()))
        .map(|package| Plugin {
            name: package_name(&package.id).to_owned(),
            enabled: package.enabled,
            link: package.link,
            needed: needed.contains(&package.id),
            shipped_on: false,
            unasked: unasked.contains(&package.id),
            folder: std::path::absolute(&package.folder).unwrap_or_else(|_| package.folder.clone()),
            icon: OwnIcon::read(&package.folder)
                .inspect_err(|problem| tracing::warn!("{}: {problem}", package.id))
                .unwrap_or_default(),
            mods: (package.contents.as_ref())
                .map(|contents| contents.mods.clone())
                .unwrap_or_default(),
            problem: package.contents.err(),
            id: package.id,
        })
        .collect();
    plugins.sort_by_key(|plugin| plugin.name.to_lowercase());
    Ok(plugins)
}

/// The ids of the packages an app in `own` requires.
pub(super) fn needed(own: &Path) -> Result<BTreeSet<String>, String> {
    let list = List::read(own)?;
    let mut needed = BTreeSet::new();
    for (id, entry) in &list.package {
        needed.extend(required(&list, &entry.folder(own, id)));
    }
    Ok(needed)
}

/// The ids in `list` of the packages the app in `folder` requires; none if
/// it holds no app.
pub(super) fn required(list: &List, folder: &Path) -> BTreeSet<String> {
    let Ok(Some(app)) = App::read(folder) else {
        return BTreeSet::new();
    };
    (app.requires.iter())
        .filter_map(|source| match beside(Some(folder), source) {
            Ok(Some(path)) => list.linked(&path),
            _ => super::source_id(source).ok(),
        })
        .collect()
}

/// The folders of the packages the app in `own` requires.
pub(crate) fn needed_folders(own: &Path) -> Vec<PathBuf> {
    let (Ok(needed), Ok(list)) = (needed(own), List::read(own)) else {
        return Vec::new();
    };
    let mut folders: BTreeMap<String, PathBuf> = (list.package.iter())
        .filter(|(id, entry)| entry.enabled && needed.contains(*id))
        .map(|(id, entry)| (id.clone(), entry.folder(own, id)))
        .filter(|(_, folder)| folder.is_dir())
        .collect();
    for (id, folder) in super::linked_requires::enabled_with_ids(&list, own) {
        folders.insert(id, folder);
    }
    folders.into_values().collect()
}

/// The folders whose packages are being changed: two installs in one folder
/// would clone into the same place, and each would write the list it read.
static CHANGING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// A folder in [`CHANGING`], taken out when dropped, also by a panic.
struct Changing(PathBuf);

impl Changing {
    /// Claims `own`, unless a change there is still going on.
    fn claim(own: &Path) -> Option<Self> {
        // Two spellings of one folder are one folder; one not made yet has
        // only the spelling it was given.
        let own = own.canonicalize().unwrap_or_else(|_| own.to_owned());
        let mut changing = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
        // Lazily: a guard made for a refused claim would free the folder.
        changing.insert(own.clone()).then(|| Self(own))
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        let mut changing = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
        changing.remove(&self.0);
    }
}

/// Runs `change` on the packages in `own`, alone there.
pub(super) fn alone<T>(
    own: &Path,
    change: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let Some(_held) = Changing::claim(own) else {
        return Err("another plugin is being changed; try again when it is done".to_owned());
    };
    change()
}

/// Installs the reviewed commit of `listing` in `own`, over the app in the
/// `shipped` folders (see [`super::writers_over`]). `ask` is given a
/// line for each thing the package asks to do beyond Luau in the app's
/// window, as [`super::approve`] prints them, and answers whether it may;
/// nothing is asked of a package that needs none. `meets` is asked next, and
/// nothing is installed before both answers.
pub fn install_with(
    own: &Path,
    shipped: &[PathBuf],
    listing: &Listing,
    ask: &dyn Fn(Vec<Ask>) -> bool,
    meets: &Meets,
) -> Result<(), String> {
    if let Some(problem) = listing.too_new() {
        return Err(problem);
    }
    if let Some(folder) = &listing.bundled {
        return bundled::install(own, shipped, &listing.repository, folder, ask, meets);
    }
    if let Some(origin) = &listing.origin {
        return repositories::install(own, shipped, &listing.id(), origin, ask, meets);
    }
    listing.check()?;
    let source = format!("{}@{}", listing.id(), listing.commit);
    install_from(own, shipped, &source, false, ask, meets)
}

/// Installs the plugin at `address`, any repository `moonframe mod install`
/// takes. Nobody reviewed it, so `ask` is always asked, with no lines when
/// the package needs nothing beyond the app's window.
pub fn install_address_with(
    own: &Path,
    shipped: &[PathBuf],
    address: &str,
    ask: &dyn Fn(Vec<Ask>) -> bool,
    meets: &Meets,
) -> Result<(), String> {
    install_from(own, shipped, address, true, ask, meets)
}

fn install_from(
    own: &Path,
    shipped: &[PathBuf],
    source: &str,
    always: bool,
    ask: &dyn Fn(Vec<Ask>) -> bool,
    meets: &Meets,
) -> Result<(), String> {
    alone(own, || {
        let id = super::source_id(source)?;
        let writers = super::writers_over(own, shipped);
        super::install(own, source, &|contents| {
            agree(own, &id, &writers, contents, always, ask, meets)
        })?;
        // One nobody reviewed is always asked about.
        updates::installed(own, &id, !always);
        Ok(())
    })
}

/// Has the user agree to `contents`, a plugin to be installed in `own` as
/// `id`, and keeps their answers.
pub(super) fn agree(
    own: &Path,
    id: &str,
    writers: &[String],
    contents: &Contents,
    always: bool,
    ask: &dyn Fn(Vec<Ask>) -> bool,
    meets: &Meets,
) -> Result<(), String> {
    debug_assert_eq!(contents.asking, Asking::Fresh);
    if contents.app.is_some() {
        return Err("it is a whole app, not a plugin".to_owned());
    }
    let asks = asks(contents, writers);
    if (always || !asks.is_empty()) && !ask(asks) {
        return Err(DECLINED.to_owned());
    }
    meets.agree(own, id, contents)?;
    super::replaced::keep(contents, own, writers)?;
    // Every capability was on the list the user just allowed.
    super::consent::choose(contents, own, true, &mut |_, _, _| Ok(true))
}

/// The problem [`install`] gives when `ask` answered no.
pub const DECLINED: &str = "declined";

/// Uninstalls the package `id` from `own`; a linked folder stays as it is.
pub fn remove(own: &Path, id: &str) -> Result<(), String> {
    alone(own, || {
        if needed(own)?.contains(id) {
            return Err("the app needs it".to_owned());
        }
        super::remove(own, id).map(drop)
    })
}

/// Turns the package `id` in `own` on or off.
pub fn set_enabled(own: &Path, id: &str, enabled: bool) -> Result<(), String> {
    alone(own, || {
        if !enabled && needed(own)?.contains(id) {
            return Err("the app needs it".to_owned());
        }
        super::set_enabled(own, id, enabled).map(drop)
    })
}

/// Keeps whether agents may use the tools of the plugin `id` without asking.
pub fn set_unasked(own: &Path, id: &str, unasked: bool) -> Result<(), String> {
    alone(own, || super::unasked::set(own, id, unasked))
}

/// [`install_with`], beside whatever is on.
#[cfg(test)]
pub(super) fn install(
    own: &Path,
    shipped: &[PathBuf],
    listing: &Listing,
    ask: &dyn Fn(Vec<Ask>) -> bool,
) -> Result<(), String> {
    install_with(own, shipped, listing, ask, &ANY)
}

/// [`install_address_with`], beside whatever is on.
#[cfg(test)]
pub(super) fn install_address(
    own: &Path,
    shipped: &[PathBuf],
    address: &str,
    ask: &dyn Fn(Vec<Ask>) -> bool,
) -> Result<(), String> {
    install_address_with(own, shipped, address, ask, &ANY)
}

#[cfg(test)]
const ANY: Meets = Meets {
    on: &[],
    ask: &|_| true,
};

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
