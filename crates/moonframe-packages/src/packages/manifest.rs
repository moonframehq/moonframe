//! A package's `moonframe.toml`: an app's `[app]`, and what each field may
//! hold, or a plugin's `[plugin]`.

use {
    super::{MANIFEST, needs, printable},
    serde::Deserialize,
    std::{fs, io::ErrorKind, path::Path},
};

/// `moonframe.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestFile {
    #[serde(default)]
    app: Option<App>,
    #[serde(default)]
    plugin: Option<Plugin>,
    /// Build-time dependency hints, interpreted by scripts/bundle_sealed.py.
    #[serde(default, rename = "bundle")]
    _bundle: Option<toml::Table>,
    /// That Moonframe's releases ship it, read by scripts/release/apps.py.
    #[serde(default)]
    release: Option<toml::Table>,
}

/// The `[plugin]` of a package that is no app.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plugin {
    #[serde(default)]
    pub(super) title: Option<String>,
    #[serde(default)]
    pub(super) description: Option<String>,
    #[serde(default)]
    pub(super) access: Option<String>,
    /// A JSON miniature as `moonframe mod icon` writes under `"miniature"`.
    #[serde(default)]
    pub(super) miniature: Option<String>,
    /// What it asks to do with the app's chats (see [`super::permissions`]).
    #[serde(default)]
    pub(super) permissions: Vec<String>,
    /// The jobs it does that one plugin is enough for, such as `memory`
    /// (see [`super::plugins::rivals`]).
    #[serde(default)]
    pub(super) provides: Vec<String>,
    /// Its own version, such as `1.2.0`, and what is new in it.
    #[serde(default)]
    pub(super) version: Option<String>,
    #[serde(default)]
    pub(super) news: Option<String>,
    /// The oldest Moonframe it works with.
    #[serde(default)]
    pub(super) moonframe: Option<String>,
    /// The oldest version of the apps it is for, by their names (see
    /// [`super::needs`]).
    #[serde(default)]
    pub(super) needs: needs::Apps,
}

/// The numbers of a version, `1`, `1.2` or `1.2.3`; none for anything else.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut numbers = [0; 3];
    let mut parts = version.split('.');
    for (index, number) in numbers.iter_mut().enumerate() {
        let Some(part) = parts.next() else {
            return (index > 0).then_some(numbers);
        };
        let digits = !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit());
        *number = digits.then(|| part.parse().ok()).flatten()?;
    }
    parts.next().is_none().then_some(numbers)
}

/// Whether `text` is a plugin's version.
pub(super) fn is_version(text: &str) -> bool {
    numbers(text).is_some()
}

/// Whether the version `a` is newer than `b`; never where one is none.
pub(super) fn newer(a: &str, b: &str) -> bool {
    matches!((numbers(a), numbers(b)), (Some(a), Some(b)) if a > b)
}

/// What the plugin whose manifest is `text` needs of the app, if this one is
/// too old: read from any manifest, as a later one may hold fields unknown here.
fn needs_later(text: &str) -> Option<String> {
    let file: toml::Table = toml::from_str(text).ok()?;
    let plugin = file.get("plugin")?.as_table()?;
    let moonframe = plugin.get("moonframe").and_then(toml::Value::as_str);
    needs::unmet(moonframe, &apps_needed(plugin))
}

/// The `needs` of `plugin`, whatever else it holds.
fn apps_needed(plugin: &toml::Table) -> needs::Apps {
    let needs = plugin.get("needs").and_then(toml::Value::as_table);
    (needs.into_iter().flatten())
        .filter_map(|(app, version)| Some((app.clone(), version.as_str()?.to_owned())))
        .collect()
}

/// What the plugin in `folder` says of itself, to list it: also one this app
/// is too old for, of which only what is known here is read. None for an app.
pub(super) fn listed(folder: &Path) -> Result<Option<Plugin>, String> {
    let text = fs::read_to_string(folder.join(MANIFEST)).unwrap_or_default();
    match later(&text) {
        Some(later) => Ok(Some(later)),
        None => plugin(folder),
    }
}

/// The plugin whose manifest is `text`, if this app is too old for it.
fn later(text: &str) -> Option<Plugin> {
    let file: toml::Table = toml::from_str(text).ok()?;
    let says = file.get("plugin")?.as_table()?;
    let word = |name: &str| Some(says.get(name)?.as_str()?.to_owned());
    let words = |name: &str| {
        let all = says.get(name).and_then(toml::Value::as_array);
        (all.into_iter().flatten())
            .filter_map(|one| Some(one.as_str()?.to_owned()))
            .collect()
    };
    let plugin = Plugin {
        title: word("title"),
        description: word("description"),
        access: word("access"),
        miniature: word("miniature"),
        permissions: words("permissions"),
        provides: words("provides"),
        version: word("version"),
        news: word("news"),
        moonframe: word("moonframe"),
        needs: apps_needed(says),
    };
    needs::all_unmet(
        plugin.moonframe.as_deref(),
        &plugin.needs,
        &plugin.permissions,
    )
    .map(|_| plugin)
}

impl ManifestFile {
    /// The one in `folder`, if there is one: an app's or a plugin's.
    fn read(folder: &Path) -> Result<Option<Self>, String> {
        let path = folder.join(MANIFEST);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
        };
        if let Some(needs) = needs_later(&text) {
            return Err(format!("it needs {needs} or newer"));
        }
        let file = toml::from_str::<Self>(&text)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        match (&file.app, &file.plugin) {
            (Some(_), Some(_)) => Err(format!(
                "{}: a package is an [app] or a [plugin], not both",
                path.display()
            )),
            (None, None) => Err(format!(
                "{}: missing [app], or a plugin's [plugin]",
                path.display()
            )),
            _ => Ok(Some(file)),
        }
    }
}

/// The `[plugin]` metadata of the package in `folder`, if it has one.
pub(super) fn plugin(folder: &Path) -> Result<Option<Plugin>, String> {
    let plugin = ManifestFile::read(folder)?.and_then(|file| file.plugin);
    let jobs = plugin.iter().flat_map(|plugin| &plugin.provides);
    if let Some(job) = jobs.into_iter().find(|job| !valid_name(job)) {
        return Err(format!(
            "{}: provides: `{}` is not a name of a-z, 0-9, - and _",
            folder.join(MANIFEST).display(),
            printable(job)
        ));
    }
    let mut apps = plugin.iter().flat_map(|plugin| plugin.needs.keys());
    if let Some(app) = apps.find(|app| !valid_name(app)) {
        return Err(format!(
            "{}: needs: `{}` is not an app's name, such as simple",
            folder.join(MANIFEST).display(),
            printable(app)
        ));
    }
    let wrong = plugin
        .iter()
        .flat_map(|plugin| [&plugin.version, &plugin.moonframe])
        .flatten()
        .chain(plugin.iter().flat_map(|plugin| plugin.needs.values()))
        .find(|version| !is_version(version))
        .cloned();
    if let Some(version) = &wrong {
        return Err(format!(
            "{}: `{}` is not a version such as 1.2.0",
            folder.join(MANIFEST).display(),
            printable(version)
        ));
    }
    Ok(plugin)
}

/// The permissions the plugin in `folder` names, as written.
pub(super) fn permissions(folder: &Path) -> Result<Vec<String>, String> {
    Ok(plugin(folder)?.unwrap_or_default().permissions)
}

/// An app package's `[app]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    /// The profile it installs as, unless the user names another.
    pub name: String,
    /// Its name for people: the menu bar's, and a bundle's. The name if
    /// none.
    #[serde(default)]
    pub title: Option<String>,
    /// Its icon, a PNG in the app's folder (best 1024 pixels square): the
    /// Dock's and a bundle's. `icon.png` if none is named.
    #[serde(default)]
    pub icon: Option<String>,
    /// Built-in mods it keeps; it brings every other mod it shows.
    #[serde(default)]
    pub(crate) keep: Vec<String>,
    /// Boolean preferences this app accepts from the config command.
    #[serde(default)]
    pub(crate) config: Vec<String>,
    /// Its mods that load only as they are first used, by name or by how
    /// their names start (`window-*`): those it shows as instances only.
    #[serde(default)]
    pub(crate) on_mount: Vec<String>,
    /// Packages it needs, as `moonframe mod install` takes them.
    #[serde(default)]
    pub requires: Vec<String>,
    /// Optional plugins it ships with, off by default in Plugins… unless
    /// `plugins_on` names them: `./` or `../` paths inside its repository.
    #[serde(default)]
    pub plugins: Vec<String>,
    /// Those of `plugins`, by their folder's name, that are on until the
    /// user turns them off: they run where they ship, so they change with
    /// the app, and nothing is installed or asked.
    #[serde(default)]
    pub plugins_on: Vec<String>,
    /// Its version (`1.2.0`): the About panel's, a bundle's, and the one
    /// Check for Updates compares with its releases.
    #[serde(default)]
    pub version: Option<String>,
    /// The GitHub repository (`owner/repo`) whose releases update it: the
    /// app menu gets Check for Updates. Needs `version`.
    #[serde(default)]
    pub(crate) updates: Option<String>,
    /// The URL schemes it opens (`["my-app"]`): its bundle claims them, and
    /// a `my-app:` link opened anywhere brings it forward and reaches its
    /// mods on `app/url`.
    #[serde(default)]
    pub schemes: Vec<String>,
    /// Whether it runs once: opened again, the one running comes forward,
    /// and takes the links it was opened with.
    #[serde(default)]
    pub(crate) single_instance: bool,
    /// Whether `moonframe.toml` has a `[release]` table (shipped in
    /// Moonframe's `apps-v<version>` GitHub releases).
    #[serde(skip)]
    pub(crate) shipped: bool,
}

impl App {
    /// The paths in `plugins` that `plugins_on` turns on, which run without
    /// the user installing them: reviewed with the app.
    pub(crate) fn plugins_that_are_on(&self) -> impl Iterator<Item = &String> {
        self.plugins.iter().filter(|source| {
            Path::new(source.trim())
                .file_name()
                .is_some_and(|name| self.plugins_on.iter().any(|one| name == one.as_str()))
        })
    }

    /// The `[app]` of the package in `folder`, if it is an app.
    pub fn read(folder: &Path) -> Result<Option<Self>, String> {
        let path = folder.join(MANIFEST);
        let Some(file) = ManifestFile::read(folder)? else {
            return Ok(None);
        };
        let Some(mut app) = file.app else {
            return Ok(None);
        };
        app.shipped = file.release.is_some();
        if !valid_name(&app.name) {
            return Err(format!(
                "{}: `{}` is not an app name: use a-z, 0-9, - and _",
                path.display(),
                printable(&app.name)
            ));
        }
        // A bundle is a folder named after the title, and its plist and
        // .desktop file hold it, so it must be a plain file name.
        if let Some(title) = &app.title
            && !valid_title(title)
        {
            return Err(format!(
                "{}: `{}` is not an app title: up to 64 characters, without \
                 control characters, / \\ < > & or a leading dot",
                path.display(),
                printable(title)
            ));
        }
        // The icon must stay inside the app's folder.
        if let Some(icon) = &app.icon
            && !valid_icon(icon)
        {
            return Err(format!(
                "{}: `{}` is not an icon path: a file inside the app's folder",
                path.display(),
                printable(icon)
            ));
        }
        // The version goes into a bundle's plist, so it is plain.
        if let Some(version) = &app.version
            && !valid_version(version)
        {
            return Err(format!(
                "{}: `{}` is not a version: digits and dots, such as 1.2.0, \
                 with an optional -pre-release",
                path.display(),
                printable(version)
            ));
        }
        if let Some(repo) = &app.updates {
            if !crate::update::valid_repo(repo) {
                return Err(format!(
                    "{}: `{}` is not a GitHub repository: owner/repo",
                    path.display(),
                    printable(repo)
                ));
            }
            if app.version.is_none() {
                return Err(format!(
                    "{}: `updates` needs the app's `version` to compare releases with",
                    path.display()
                ));
            }
        }
        if let Some(scheme) = app.schemes.iter().find(|scheme| !valid_scheme(scheme)) {
            return Err(format!(
                "{}: `{}` is not a URL scheme an app may claim: a lowercase letter, then \
                 up to 63 of a-z 0-9 + - ., and none the web or the system owns (http, \
                 file, mailto, ...)",
                path.display(),
                printable(scheme)
            ));
        }
        Ok(Some(app))
    }
}

/// Whether `version` reads as one: `1.2.0`, `1.2.0-beta.1`.
fn valid_version(version: &str) -> bool {
    let (core, pre) = version.split_once('-').unwrap_or((version, ""));
    !core.is_empty()
        && core.split('.').count() <= 4
        && core
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        && pre
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        && !(version.contains('-') && pre.is_empty())
}

/// A name for a profile or app: lowercase letters, digits, `-` and `_`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-' | '_'))
}

/// Whether `title` can name a bundle folder and sit in a plist unescaped.
pub(crate) fn valid_title(title: &str) -> bool {
    !title.trim().is_empty()
        && title.chars().count() <= 64
        && !title.starts_with('.')
        && !title
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | '&' | ':'))
}

/// Schemes the web or the system owns, which no app takes over. Sealed
/// builds check the same list (`scripts/sealed_plan.py`), which a test
/// compares.
const RESERVED_SCHEMES: &[&str] = &[
    // keep-sorted start
    "about",
    "blob",
    "data",
    "facetime",
    "file",
    "ftp",
    "http",
    "https",
    "javascript",
    "mailto",
    "sms",
    "ssh",
    "tel",
    "ws",
    "wss",
    // keep-sorted end
];

/// Whether an app may claim the URL scheme `scheme`: RFC 3986's letters,
/// lowercase (the system matches schemes in any case), and not one of
/// [`RESERVED_SCHEMES`].
pub fn valid_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && scheme.len() <= 64
        && chars.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '+' | '-' | '.'))
        && !RESERVED_SCHEMES.contains(&scheme)
}

/// Whether `icon` is a relative path that stays inside the app's folder.
fn valid_icon(icon: &str) -> bool {
    !icon.is_empty()
        && !icon.chars().any(char::is_control)
        && Path::new(icon)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}
