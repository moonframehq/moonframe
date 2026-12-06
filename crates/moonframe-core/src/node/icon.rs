//! The bundled icons and the names that pick one.

use {
    crate::Roots,
    std::{
        cell::RefCell,
        collections::{BTreeMap, BTreeSet},
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
    },
};

/// The largest app icon file read: an icon is a few hundred bytes, and a
/// package's files are not to be trusted with the app's memory.
pub const MAX_APP_ICON_BYTES: u64 = 256 * 1024;
/// The most app icons the app's folders are read for, and the most bytes
/// in all: what loading them costs stays that of a few Luau files.
pub const MAX_APP_ICONS: usize = 1024;
pub const MAX_APP_ICONS_BYTES: u64 = 4 * 1024 * 1024;

/// Bumped as the app folders' icons change, so a drawn icon's path (and
/// what a renderer keeps for it) is new.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// What names an app's own icon: this, then its name, the file
/// `icons/app-NAME.svg` in the host's assets or in the app's folders
/// (`app-sessions` is `icons/app-sessions.svg`).
pub const APP_ICON: &str = "app-";
/// What an app icon the host does not ship draws instead: a dashed outline,
/// so a missing file shows as a gap to fill rather than nothing at all.
pub const MISSING_APP_ICON: &str = "circle-dashed";
/// The longest name an app icon takes after [`APP_ICON`].
const MAX_APP_ICON: usize = 64;

/// One of [`ICONS`], or an icon the host app ships (`app-…`, see
/// [`APP_ICON`]); anything else is refused when the view is read, so a typo
/// is an error rather than a blank space. A host's icon is only checked for
/// its shape: one the host lacks draws [`MISSING_APP_ICON`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconName(Name);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Name {
    Bundled(&'static str),
    App(Arc<str>),
}

impl IconName {
    pub fn new(name: &str) -> Option<Self> {
        if let Some(rest) = name.strip_prefix(APP_ICON) {
            return app_icon(rest).then(|| Self(Name::App(name.into())));
        }
        ICONS
            .binary_search(&name)
            .ok()
            .map(|index| Self(Name::Bundled(ICONS[index])))
    }

    pub fn name(&self) -> &str {
        match &self.0 {
            Name::Bundled(name) => name,
            Name::App(name) => name,
        }
    }

    /// The name when Moonframe bundles the icon, not the host app.
    pub fn bundled(&self) -> Option<&'static str> {
        match self.0 {
            Name::Bundled(name) => Some(name),
            Name::App(_) => None,
        }
    }

    /// Where the app's assets keep it. An app icon's path carries the
    /// folders' generation (`?3`), so one edited on disk draws anew.
    pub fn path(&self) -> String {
        match &self.0 {
            Name::Bundled(name) => format!("icons/{name}.svg"),
            Name::App(name) => {
                format!("icons/{name}.svg?{}", GENERATION.load(Ordering::Relaxed))
            },
        }
    }
}

/// Whether `rest`, after [`APP_ICON`], is a name an app icon may have:
/// lowercase words of letters and digits joined by single hyphens.
fn app_icon(rest: &str) -> bool {
    !rest.is_empty()
        && rest.len() <= MAX_APP_ICON
        && rest.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// The icons the app's folders ship, by name: each `icons/app-NAME.svg` in
/// a layer (the app's, a package's, a single-mod package's, the user's), a
/// higher layer's over a lower one's.
pub fn app_icon_files(roots: &Roots) -> BTreeMap<String, PathBuf> {
    let mut files = roots.entries_everywhere("icons", "svg");
    files.retain(|name, _| IconName::new(name).is_some_and(|icon| icon.bundled().is_none()));
    files
}

/// The app folders' icons read, by name: each file's bytes, or why it is
/// not taken (larger than [`MAX_APP_ICON_BYTES`], unreadable); at most
/// [`MAX_APP_ICONS`]. Read as the app loads, never as it draws.
pub fn read_app_icons(roots: &Roots) -> BTreeMap<String, Result<Arc<[u8]>, String>> {
    let mut total = 0;
    app_icon_files(roots)
        .into_iter()
        .take(MAX_APP_ICONS)
        .map(|(name, path)| {
            let read = match std::fs::metadata(&path) {
                Ok(meta) if meta.len() > MAX_APP_ICON_BYTES => Err(format!(
                    "{} is larger than {} KiB",
                    path.display(),
                    MAX_APP_ICON_BYTES / 1024
                )),
                Ok(meta) if total + meta.len() > MAX_APP_ICONS_BYTES => Err(format!(
                    "{}: the app's icons pass {} MiB in all",
                    path.display(),
                    MAX_APP_ICONS_BYTES / (1024 * 1024)
                )),
                Ok(meta) => {
                    total += meta.len();
                    std::fs::read(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))
                        .and_then(|bytes| {
                            shapes_alone(&bytes)
                                .map_err(|problem| format!("{}: {problem}", path.display()))?;
                            Ok(Arc::from(bytes))
                        })
                },
                Err(error) => Err(format!("{}: {error}", path.display())),
            };
            (name, read)
        })
        .collect()
}

/// What an icon may not hold: a picture or a document of its own (which a
/// renderer would decode however large it claims to be), inline data, a
/// script or an entity. An icon is shapes in `currentColor`. (Its
/// `xmlns="http://…"` names a namespace, which loads nothing.)
const NOT_IN_AN_ICON: &[&str] = &[
    "<image",
    "<feimage",
    "<foreignobject",
    "<script",
    "<!entity",
    "data:",
];

/// Whether `bytes` is an SVG of shapes alone, as an icon is.
fn shapes_alone(bytes: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "is not UTF-8 text".to_owned())?;
    let lower = text.to_ascii_lowercase();
    if !lower.contains("<svg") {
        return Err("is no SVG".to_owned());
    }
    match NOT_IN_AN_ICON.iter().find(|what| lower.contains(**what)) {
        Some(what) => Err(format!("holds `{what}`: an icon is shapes alone")),
        None => Ok(()),
    }
}

/// Says the app folders' icons changed: the paths drawn from now on are
/// new, so no renderer draws an old one from what it kept.
pub fn app_icons_changed() {
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

thread_local! {
    /// The app icons views read on this thread, while a check notes them.
    static NOTED: RefCell<Option<BTreeSet<String>>> = const { RefCell::new(None) };
}

/// Starts noting the app icons the views read on this thread: a check
/// then finds the ones nothing ships. Off otherwise, so a view pays nothing.
pub fn note_app_icons() {
    NOTED.set(Some(BTreeSet::new()));
}

/// The app icons noted since [`note_app_icons`], and stops noting.
pub fn noted_app_icons() -> BTreeSet<String> {
    NOTED.take().unwrap_or_default()
}

/// Notes `name` if a check is noting.
pub(crate) fn note(name: &IconName) {
    if name.bundled().is_none() {
        NOTED.with_borrow_mut(|noted| {
            if let Some(noted) = noted {
                noted.insert(name.name().to_owned());
            }
        });
    }
}
