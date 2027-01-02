//! The app's assets: its own icons (`assets/icons`, embedded in the binary)
//! over gpui-kit's bundled Lucide set, so `ui.icon` names either and a
//! bundle ships both without copying files. A host app's assets
//! ([`crate::Moonframe::assets`]) go over both, so its views find theirs.
//! An app icon (`icons/app-NAME.svg`) is the host's, else the app folders'
//! own ([`set_app_folders`]), else a placeholder.

use {
    gpui_kit::{AssetSource, Result, SharedString},
    moonframe_core::{IconName, Roots},
    std::{
        borrow::Cow,
        collections::BTreeMap,
        sync::{
            Arc, RwLock,
            atomic::{AtomicU64, Ordering},
        },
    },
};

struct FolderIcons {
    generation: u64,
    icons: BTreeMap<String, Arc<[u8]>>,
}

/// The app icons the app's folders ship, by name, read as the app loads
/// and reloads (never as it draws).
static FOLDER_ICONS: RwLock<FolderIcons> = RwLock::new(FolderIcons {
    generation: 0,
    icons: BTreeMap::new(),
});

/// Monotonic ticket for each load or reload so an older background read can
/// never overwrite a newer set of icons.
static NEXT_RELOAD: AtomicU64 = AtomicU64::new(0);

fn next_generation() -> u64 {
    NEXT_RELOAD.fetch_add(1, Ordering::AcqRel) + 1
}

/// Reads the app icons `roots`' folders ship, for [`Assets`] to serve;
/// when they changed, the paths drawn from now on are new, so GPUI draws
/// an edited one anew.
pub(crate) fn set_app_folders(roots: &Roots) {
    let generation = next_generation();
    keep_folder_icons(generation, read_folder_icons(roots));
}

/// The icons `roots`' folders ship, read: any thread.
fn read_folder_icons(roots: &Roots) -> BTreeMap<String, Arc<[u8]>> {
    let mut icons = BTreeMap::new();
    for (name, read) in moonframe_core::read_app_icons(roots) {
        match read {
            Ok(bytes) => {
                icons.insert(name, bytes);
            },
            Err(problem) => tracing::warn!("icon `{name}`: {problem}"),
        }
    }
    icons
}

/// Serves `icons` from now on when `generation` is still the latest reload;
/// returns whether the served icons changed.
fn keep_folder_icons(generation: u64, icons: BTreeMap<String, Arc<[u8]>>) -> bool {
    let Ok(mut kept) = FOLDER_ICONS.write() else {
        return false;
    };
    if generation <= kept.generation || generation < NEXT_RELOAD.load(Ordering::Acquire) {
        return false;
    }
    kept.generation = generation;
    if kept.icons == icons {
        return false;
    }
    kept.icons = icons;
    moonframe_core::app_icons_changed();
    true
}

/// As the app reloads or its packages change: reads the folders' icons on
/// a background thread, then draws again with them if they changed, so no
/// frame waits on the files. (Not in a test build, as `load_app_folders`.)
pub(crate) fn reload_app_folders(
    roots: Roots,
    cx: &mut gpui_kit::Context<crate::app::MoonframeApp>,
) {
    #[cfg(not(test))]
    {
        use gpui_kit::AppContext as _;
        let generation = next_generation();
        cx.spawn(async move |this, cx| {
            let icons = cx
                .background_spawn(async move { read_folder_icons(&roots) })
                .await;
            if keep_folder_icons(generation, icons) {
                let _ = this.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    }
    #[cfg(test)]
    let _ = (roots, cx);
}

/// [`set_app_folders`], as the app first loads, before any frame. Not
/// in a test build: there every test that opens a workspace would replace
/// the map the process shares, under the tests that read it.
pub(crate) fn load_app_folders(roots: &Roots) {
    #[cfg(not(test))]
    set_app_folders(roots);
    #[cfg(test)]
    let _ = roots;
}

/// The app folders' icon `name` (`app-…`), if one ships it.
fn folder_icon(name: &str) -> Option<Arc<[u8]>> {
    FOLDER_ICONS.read().ok()?.icons.get(name).cloned()
}

/// Whether `name` is an app's own icon, not a bundled one named like them
/// (`app-window`).
fn app_icon(name: &str) -> bool {
    name.starts_with(moonframe_core::APP_ICON)
        && IconName::new(name).is_none_or(|icon| icon.bundled().is_none())
}

/// The icons Moonframe adds; see `assets/icons/LICENSES.md`.
#[derive(rust_embed::RustEmbed)]
#[folder = "../../assets"]
#[include = "icons/*.svg"]
#[include = "pointers/*.svg"]
struct Ours;

/// The host's first, then ours, then gpui-kit's.
#[derive(Default)]
pub(crate) struct Assets {
    host: Option<Arc<dyn AssetSource>>,
}

impl Assets {
    pub(crate) fn new(host: Option<Arc<dyn AssetSource>>) -> Self {
        Self { host }
    }
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // An app icon's path carries the folders' generation (`?3`).
        let path = path.split_once('?').map_or(path, |(path, _)| path);
        // A path the host lacks is a miss however it says so: some sources
        // answer `None`, others an error, as gpui-kit's does.
        if let Some(Ok(Some(data))) = self.host.as_ref().map(|host| host.load(path)) {
            return Ok(Some(data));
        }
        // An app icon is the host's, else the app folders': when neither
        // ships it, the placeholder.
        if let Some(name) = path
            .strip_prefix("icons/")
            .and_then(|name| name.strip_suffix(".svg"))
            .filter(|name| app_icon(name))
        {
            if let Some(data) = folder_icon(name) {
                return Ok(Some(Cow::Owned(data.to_vec())));
            }
            return self.load(&format!("icons/{}.svg", moonframe_core::MISSING_APP_ICON));
        }
        match Ours::get(path) {
            Some(file) => Ok(Some(file.data)),
            None => gpui_kit::assets::AllAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut found = self
            .host
            .as_ref()
            .and_then(|host| host.list(path).ok())
            .unwrap_or_default();
        for name in Ours::iter().filter(|name| name.starts_with(path)) {
            let name = SharedString::from(name.into_owned());
            if !found.contains(&name) {
                found.push(name);
            }
        }
        for name in gpui_kit::assets::AllAssets.list(path)? {
            if !found.contains(&name) {
                found.push(name);
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// A host with one icon of its own and one of Moonframe's names, which
    /// answers an error for any other path, as gpui-kit's source does.
    struct Host;

    impl AssetSource for Host {
        fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
            match path {
                "icons/host-only.svg"
                | "icons/cpu.svg"
                | "icons/app-sessions.svg"
                | "icons/app-host-over-folder.svg" => Ok(Some(Cow::Borrowed(b"host".as_slice()))),
                _ => Err(std::io::Error::other(path.to_owned()).into()),
            }
        }

        fn list(&self, path: &str) -> Result<Vec<SharedString>> {
            Ok(["icons/host-only.svg", "icons/cpu.svg"]
                .into_iter()
                .filter(|name| name.starts_with(path))
                .map(SharedString::from)
                .collect())
        }
    }

    fn with_host() -> Assets {
        Assets::new(Some(Arc::new(Host)))
    }

    #[test]
    fn a_host_asset_wins_and_the_rest_fall_through() {
        let assets = with_host();
        let host = Some(Cow::Borrowed(b"host".as_slice()));
        assert_eq!(assets.load("icons/host-only.svg").unwrap(), host);
        assert_eq!(assets.load("icons/cpu.svg").unwrap(), host);
        let ours = assets.load("icons/agent-claude.svg").unwrap().unwrap();
        assert_ne!(ours.as_ref(), b"host");
        assert!(assets.load("icons/no-such-icon.svg").is_err());
    }

    #[test]
    fn an_app_icon_is_the_host_s_or_the_placeholder() {
        let path = IconName::new("app-sessions").unwrap().path();
        assert_eq!(
            with_host().load(&path).unwrap(),
            Some(Cow::Borrowed(b"host".as_slice()))
        );
        // Without a host that ships it, the placeholder, never nothing.
        let placeholder = Assets::default()
            .load(&format!("icons/{}.svg", moonframe_core::MISSING_APP_ICON))
            .unwrap();
        assert!(placeholder.is_some());
        assert_eq!(Assets::default().load(&path).unwrap(), placeholder);
        let missing = IconName::new("app-missing").unwrap().path();
        assert_eq!(with_host().load(&missing).unwrap(), placeholder);
        // One Moonframe bundles under such a name is that one.
        let bundled = IconName::new("app-window").unwrap().path();
        let drawn = Assets::default().load(&bundled).unwrap();
        assert!(drawn.is_some());
        assert_ne!(drawn, placeholder);
    }

    /// Held by each test that updates the shared folder icons map.
    static FOLDERS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn an_app_folders_icon_is_drawn_when_the_host_lacks_it() {
        let _folders = FOLDERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let folder = tempfile::tempdir().unwrap();
        let icons = folder.path().join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        // Names no other test reads, as the map is the process's.
        std::fs::write(icons.join("app-folder-share.svg"), b"<svg>folder</svg>").unwrap();
        // The host's own wins over a folder's of the same name.
        std::fs::write(icons.join("app-host-over-folder.svg"), b"<svg>folder</svg>").unwrap();
        set_app_folders(&Roots::new([folder.path().to_owned()]));
        // As drawn: the path carries the folders' generation.
        let drawn = IconName::new("app-folder-share").unwrap().path();
        assert!(drawn.contains('?'), "{drawn}");
        let folder_svg = Some(b"<svg>folder</svg>".as_slice());
        assert_eq!(with_host().load(&drawn).unwrap().as_deref(), folder_svg);
        let host = with_host().load("icons/app-host-over-folder.svg").unwrap();
        assert_eq!(host.as_deref(), Some(b"host".as_slice()));
    }

    #[test]
    fn an_older_reload_never_overwrites_newer_icons() {
        let _folders = FOLDERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let older_gen = next_generation();
        let newer_gen = next_generation();
        let older: BTreeMap<String, Arc<[u8]>> = [(
            "app-race-order".to_owned(),
            Arc::from(b"<svg><circle cx='1' cy='1' r='1'/></svg>".as_slice()),
        )]
        .into();
        let newer: BTreeMap<String, Arc<[u8]>> = [(
            "app-race-order".to_owned(),
            Arc::from(b"<svg><rect width='2' height='2'/></svg>".as_slice()),
        )]
        .into();
        // Even if the older reload finishes before the newer one, it is already
        // superseded and must not install stale icons.
        assert!(!keep_folder_icons(older_gen, older.clone()));
        assert!(keep_folder_icons(newer_gen, newer.clone()));
        assert_eq!(
            folder_icon("app-race-order").as_deref(),
            Some(b"<svg><rect width='2' height='2'/></svg>".as_slice())
        );
        // And if an older reload finishes after the newer one, it is ignored.
        assert!(!keep_folder_icons(older_gen, older));
        assert_eq!(
            folder_icon("app-race-order").as_deref(),
            Some(b"<svg><rect width='2' height='2'/></svg>".as_slice())
        );
    }

    #[test]
    fn a_host_asset_is_listed_once_beside_the_others() {
        let listed = with_host().list("icons/").unwrap();
        let count = |path: &str| listed.iter().filter(|name| name.as_ref() == path).count();
        assert_eq!(count("icons/host-only.svg"), 1);
        assert_eq!(count("icons/cpu.svg"), 1);
        assert_eq!(count("icons/agent-claude.svg"), 1);
    }

    #[test]
    fn every_icon_name_has_an_svg() {
        let missing: Vec<&str> = moonframe_core::ICONS
            .iter()
            .copied()
            .filter(|name| {
                let path = IconName::new(name).unwrap().path();
                !matches!(Assets::default().load(&path), Ok(Some(_)))
            })
            .collect();
        assert!(missing.is_empty(), "no SVG for {missing:?}");
    }

    #[test]
    fn full_lucide_catalog_is_bundled() {
        for name in [
            "check-check",
            "camera",
            "map-pin",
            "phone",
            "video",
            "flame",
        ] {
            let path = IconName::new(name).unwrap().path();
            assert!(
                matches!(Assets::default().load(&path), Ok(Some(_))),
                "{path} should load from the bundled Lucide catalog"
            );
        }
    }

    #[test]
    fn our_icons_are_listed_and_tinted_by_the_text_color() {
        let ours: Vec<String> = Ours::iter().map(|name| name.into_owned()).collect();
        assert!(ours.len() > 50, "{ours:?}");
        for path in &ours {
            let name = path.strip_suffix(".svg").unwrap();
            // An agent's pointer is the app's to draw, not a mod's icon.
            if !name.starts_with("pointers/") {
                let name = name.strip_prefix("icons/").unwrap();
                assert!(IconName::new(name).is_some(), "{name} is not in ICONS");
            }
            let svg = String::from_utf8(Ours::get(path).unwrap().data.into_owned()).unwrap();
            // A square box, and no color of its own: GPUI draws it as a mask
            // in the text color.
            assert!(svg.contains("viewBox=\"0 0 24 24\""), "{name}: not 24×24");
            assert!(!svg.contains("fill=\"#"), "{name}: a fixed fill");
            assert!(!svg.contains("stroke=\"#"), "{name}: a fixed stroke");
            assert!(svg.contains("currentColor"), "{name}: not currentColor");
        }
        let listed = Assets::default().list("icons/").unwrap();
        assert!(
            listed
                .iter()
                .any(|name| name.as_ref() == "icons/agent-claude.svg")
        );
        assert!(listed.iter().any(|name| name.as_ref() == "icons/cpu.svg"));
    }
}
