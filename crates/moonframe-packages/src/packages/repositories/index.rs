//! `moonframe-plugins.json`, the list at the root of a plugin repository:
//!
//! ```json
//! {
//!   "name": "Acme",
//!   "apps": ["simple"],
//!   "plugins": [
//!     { "folder": "plugins/clock", "title": "Clock", "description": "The time" }
//!   ]
//! }
//! ```
//!
//! It holds all that is shown of the plugins before they are installed, so
//! showing them takes one file and none of theirs. `moonframe mod index`
//! writes it from what the plugins say of themselves. A repository may go
//! without: [`super::discover`] then makes it here.

use {
    super::{
        super::{
            App,
            manifest::{self, valid_name},
            plugins::{Listing, MOST, OwnIcon, title_case},
            printable,
            source::package_name,
        },
        MANIFEST, Origin,
    },
    serde::{Deserialize, Serialize},
    serde_json::{Map, Value},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::Path,
    },
};

pub const FILE: &str = "moonframe-plugins.json";
/// The most it may hold, in bytes, icons and all.
pub(super) const LARGEST: usize = 4 * 1024 * 1024;
/// The most characters of the repository's name.
const NAME: usize = 40;
/// How many folders deep a plugin may be.
pub(super) const DEEPEST: usize = 4;
/// What at its root makes a folder a package.
pub(super) const MARKS: &[&str] = &[MANIFEST, "main.luau", "mods", "providers", "components"];

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Index {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// The apps its plugins are for, by the `name` in their `moonframe.toml`,
    /// where a plugin doesn't say; every app if nothing does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    apps: Option<Vec<String>>,
    /// Each read on its own: a later Moonframe may write one this can't.
    plugins: Vec<Value>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// One plugin in the list. Only its folder must be there.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub(in super::super) struct Entry {
    /// Its folder in the repository. The last part is the plugin's name.
    folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in super::super) title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in super::super) description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in super::super) access: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    apps: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in super::super) icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in super::super) miniature: Option<Value>,
    /// What it needs of the app, which one too old for it shows in place of
    /// offering it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in super::super) moonframe: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in super::super) permissions: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in super::super) needs: BTreeMap<String, String>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl Entry {
    pub(in super::super) fn name(&self) -> &str {
        package_name(&self.folder)
    }

    /// The plugin in `folder`, of which nothing is known yet.
    pub(super) fn at(folder: &str) -> Result<Self, String> {
        let entry = Self {
            folder: folder.to_owned(),
            ..Self::default()
        };
        entry.check().map(|()| entry)
    }

    fn check(&self) -> Result<(), String> {
        if !valid_folder(&self.folder) {
            return Err(format!(
                "`{}` is not a folder inside the repository",
                printable(&self.folder)
            ));
        }
        if !valid_name(self.name()) {
            return Err(format!(
                "{}: a plugin's folder is named with a-z, 0-9, - and _",
                self.folder
            ));
        }
        Ok(())
    }
}

/// Whether `folder` is a plain path that stays inside the repository.
pub(super) fn valid_folder(folder: &str) -> bool {
    folder.split('/').all(|part| {
        !part.starts_with(['.', '-'])
            && !part.is_empty()
            && (part.chars()).all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    })
}

pub(super) fn parse(text: &str) -> Result<Index, String> {
    if text.len() > LARGEST {
        return Err(format!("{FILE} is over {} MB", LARGEST / 1024 / 1024));
    }
    serde_json::from_str(text).map_err(|error| format!("cannot read {FILE}: {error}"))
}

impl Index {
    pub(super) fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    pub(super) fn push(&mut self, entry: Entry) -> Result<(), String> {
        let entry = serde_json::to_value(entry).map_err(|error| error.to_string())?;
        self.plugins.push(entry);
        Ok(())
    }

    /// As its file is.
    pub(super) fn written(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self)
            .map(|text| format!("{text}\n"))
            .map_err(|error| error.to_string())
    }

    /// Its name for people, if it can be shown.
    pub(super) fn name(&self) -> Option<&str> {
        (self.name.as_deref()).filter(|name| {
            !name.trim().is_empty() && name.chars().count() <= NAME && printable(name) == **name
        })
    }

    /// The plugins for `app`, or for any, by title. One that can't be read is
    /// left out, not the whole list.
    pub(super) fn listings(
        self,
        app: Option<&str>,
        origin: &dyn Fn(&str) -> Origin,
    ) -> Vec<Listing> {
        let every = self.apps;
        let mut seen = BTreeSet::new();
        let mut found: Vec<Listing> = (self.plugins.into_iter())
            .filter_map(|value| {
                let entry = serde_json::from_value::<Entry>(value)
                    .map_err(|error| error.to_string())
                    .and_then(|entry| entry.check().map(|()| entry))
                    .inspect_err(|problem| tracing::warn!("a plugin is left out: {problem}"))
                    .ok()?;
                let ours = app.is_none_or(|app| {
                    let apps = entry.apps.as_ref().or(every.as_ref());
                    apps.is_none_or(|apps| apps.iter().any(|name| name == app))
                });
                if !ours || !seen.insert(entry.name().to_owned()) {
                    return None;
                }
                let folder = entry.folder.clone();
                Listing::from_repository(origin(&folder), entry)
                    .inspect_err(|problem| {
                        tracing::warn!("the plugin {folder} is left out: {problem}");
                    })
                    .ok()
            })
            .take(MOST)
            .collect();
        found.sort_by_key(|listing| listing.title.to_lowercase());
        found
    }
}

/// The list for the plugins in the folders of `root`, as its file is to be:
/// what each says in its `moonframe.toml`, with its icon, or what `draw`
/// makes of one without. The name, the apps and what else is in the file
/// now stay.
pub fn make(root: &Path, draw: &dyn Fn(&Path) -> Option<Value>) -> Result<String, String> {
    let path = root.join(FILE);
    let mut index = match fs::read_to_string(&path) {
        Ok(text) => parse(&text)?,
        Err(_) => Index::default(),
    };
    if is_package(root) {
        return Err(format!(
            "{} is one plugin: put each plugin in a folder of its own",
            root.display()
        ));
    }
    let mut before: Vec<Entry> = (index.plugins.drain(..))
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect();
    let mut folders = Vec::new();
    search(root, "", DEEPEST, &mut folders)?;
    folders.sort();
    if folders.is_empty() {
        return Err(format!("no plugin is in the folders of {}", root.display()));
    }
    let mut names = BTreeSet::new();
    for folder in folders {
        let at = before.iter().position(|entry| entry.folder == folder);
        let mut entry = at.map_or_else(Entry::default, |at| before.swap_remove(at));
        entry.folder = folder;
        entry.check()?;
        if !names.insert(entry.name().to_owned()) {
            return Err(format!("two folders are named {}", entry.name()));
        }
        entry.describe(&root.join(&entry.folder), draw)?;
        index.push(entry)?;
    }
    if index.plugins.len() > MOST {
        return Err(format!(
            "over {MOST} plugins: the app shows no more of one repository"
        ));
    }
    let written = index.written()?;
    // As the app would refuse it.
    parse(&written).map_err(|problem| {
        format!("{problem}; make the plugins' icons smaller, or leave some out")
    })?;
    Ok(written)
}

impl Entry {
    /// Takes what the plugin in `folder` says of itself.
    pub(super) fn describe(
        &mut self,
        folder: &Path,
        draw: &dyn Fn(&Path) -> Option<Value>,
    ) -> Result<(), String> {
        let says = manifest::listed(folder)?.unwrap_or_default();
        self.title = (says.title.or(self.title.take())).or_else(|| Some(title_case(self.name())));
        self.description = says.description.or(self.description.take());
        self.access = says.access.or(self.access.take());
        // Only ever what it says now, as the app goes by them.
        (self.moonframe, self.permissions, self.needs) =
            (says.moonframe, says.permissions, says.needs);
        let own = OwnIcon::read(folder).map_err(|problem| format!("{}: {problem}", self.folder))?;
        if let Some(icon) = own {
            (self.icon, self.miniature) = (Some(icon.written()), None);
            return Ok(());
        }
        let miniature = match says.miniature {
            Some(text) => serde_json::from_str(&text)
                .map_err(|error| format!("{}: miniature: {error}", self.folder))
                .map(Some)?,
            None => draw(folder),
        };
        // One that draws nothing here may have been given a picture by hand.
        if miniature.is_some() {
            (self.icon, self.miniature) = (None, miniature);
        }
        Ok(())
    }
}

fn is_package(folder: &Path) -> bool {
    MARKS.iter().any(|name| folder.join(name).exists())
}

/// Finds the plugins in the folders of `root`/`inside`, `deep` down at most.
fn search(root: &Path, inside: &str, deep: usize, found: &mut Vec<String>) -> Result<(), String> {
    let dir = root.join(inside);
    let failed = |error: std::io::Error| format!("{}: {error}", dir.display());
    for entry in fs::read_dir(&dir).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        // A link is none: `file_type` does not follow it.
        let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !folder || name.starts_with('.') || ["target", "node_modules"].contains(&name) {
            continue;
        }
        let path = match inside {
            "" => name.to_owned(),
            inside => format!("{inside}/{name}"),
        };
        if !is_package(&entry.path()) {
            if deep > 1 {
                search(root, &path, deep - 1, found)?;
            }
        } else if manifest::listed(&entry.path())?.is_some() || App::read(&entry.path())?.is_none()
        {
            // Also a plugin this Moonframe is too old for.
            found.push(path);
        }
    }
    Ok(())
}
