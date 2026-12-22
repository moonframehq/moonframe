//! `ui.icon`'s SVGs as Rune icons. The app's own come from `assets/icons`;
//! the Lucide ones the GPUI build takes from gpui-kit are vendored in
//! `icons/`, as that crate links GPUI.

use {
    moonframe_core::{IconName, Roots},
    rune::text::Icon,
    std::{
        borrow::Cow,
        cell::RefCell,
        collections::{BTreeMap, HashMap},
        sync::{
            Arc, Mutex, RwLock,
            atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        },
    },
};

type IconMap = BTreeMap<String, (Arc<[u8]>, &'static Icon)>;

struct FolderIcons {
    generation: u64,
    icons: IconMap,
}

/// The app icons the app's folders ship, parsed as the app loads and
/// reloads (never as it draws), by name, with the bytes each came from.
static FOLDER_ICONS: RwLock<FolderIcons> = RwLock::new(FolderIcons {
    generation: 0,
    icons: BTreeMap::new(),
});

/// Monotonic ticket for each load or reload so an older background read can
/// never overwrite a newer set of icons.
static NEXT_RELOAD: AtomicU64 = AtomicU64::new(0);

/// Bumped whenever the installed folder icons change so every window knows to
/// draw again.
static ICONS_VERSION: AtomicU64 = AtomicU64::new(0);

/// True while the background startup icon load is still running, so windows
/// that open before it finishes can register their waker once.
static STARTUP_LOADING: AtomicBool = AtomicBool::new(false);
static STARTUP_WAKERS: Mutex<Option<Vec<rune::Waker>>> = Mutex::new(None);

/// Registers `waker` to be woken if the background startup icon load finishes
/// after the first poll and installs new icons. Fast-paths to one atomic load
/// once startup icon loading has finished.
pub(crate) fn attach_startup_waker(waker: Option<&rune::Waker>) {
    if !STARTUP_LOADING.load(Ordering::Acquire) {
        return;
    }
    let Some(waker) = waker else {
        return;
    };
    let mut slot = STARTUP_WAKERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(wakers) = slot.as_mut() {
        wakers.push(Arc::clone(waker));
    }
}

/// Current version of the folder icons map; bumps only when icons change.
pub(crate) fn version() -> u64 {
    ICONS_VERSION.load(Ordering::Acquire)
}

fn next_generation() -> u64 {
    NEXT_RELOAD.fetch_add(1, Ordering::AcqRel) + 1
}

/// Reads and parses the app icons `roots`' folders ship, off any frame: an
/// icon whose bytes did not change keeps what was parsed (and leaked) for
/// it, so reloading costs nothing more; an edited one is parsed anew.
/// Disk I/O and parsing happen without holding [`FOLDER_ICONS`], so drawing
/// never blocks on them.
pub(crate) fn set_app_folders(roots: &Roots) {
    let generation = next_generation();
    let read = moonframe_core::read_app_icons(roots);
    install_app_folders(generation, read);
}

/// Installs `read` for `generation` if no newer reload has started; returns
/// whether the served icons changed.
fn install_app_folders(generation: u64, read: BTreeMap<String, Result<Arc<[u8]>, String>>) -> bool {
    if generation < NEXT_RELOAD.load(Ordering::Acquire) {
        return false;
    }
    let mut existing = FOLDER_ICONS
        .read()
        .map(|kept| kept.icons.clone())
        .unwrap_or_default();
    let mut icons = IconMap::new();
    for (name, entry) in read {
        if generation < NEXT_RELOAD.load(Ordering::Acquire) {
            return false;
        }
        let bytes = match entry {
            Ok(bytes) => bytes,
            Err(problem) => {
                tracing::warn!("icon `{name}`: {problem}");
                continue;
            },
        };
        match existing.remove(&name) {
            Some((old, icon)) if old == bytes => {
                icons.insert(name, (old, icon));
            },
            previous => match parse(&name, &bytes) {
                Ok(icon) => {
                    icons.insert(name, (bytes, icon));
                },
                Err(ParseError::Budget) => {
                    // Past the budget, the version drawn stays.
                    if let Some((old, icon)) = previous {
                        icons.insert(name, (old, icon));
                    }
                },
                Err(ParseError::Invalid) => {
                    tracing::warn!("icon `{name}`: not an SVG this backend draws");
                },
            },
        }
    }
    let Ok(mut kept) = FOLDER_ICONS.write() else {
        return false;
    };
    if generation <= kept.generation || generation < NEXT_RELOAD.load(Ordering::Acquire) {
        return false;
    }
    kept.generation = generation;
    let changed = kept.icons.len() != icons.len()
        || kept
            .icons
            .iter()
            .zip(icons.iter())
            .any(|((k1, (b1, _)), (k2, (b2, _)))| k1 != k2 || b1 != b2);
    if !changed {
        return false;
    }
    kept.icons = icons;
    ICONS_VERSION.fetch_add(1, Ordering::Release);
    true
}

/// [`set_app_folders`], as the app first loads. In live launches this runs on
/// a background thread so disk reads and SVG validation overlap with AppKit
/// and Metal initialization instead of delaying the first frame; `--snap`
/// keeps it synchronous so single-frame captures never race custom icons.
/// Not in a test build: there every test that opens a workspace would replace
/// the map the process shares, under the tests that read it.
pub(crate) fn load_app_folders(roots: &Roots) {
    #[cfg(not(test))]
    {
        let headless_snap = std::env::args_os().any(|arg| arg == "--snap");
        if headless_snap {
            set_app_folders(roots);
            return;
        }
        let generation = next_generation();
        let bg_roots = roots.clone();
        {
            let mut slot = STARTUP_WAKERS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *slot = Some(Vec::new());
            STARTUP_LOADING.store(true, Ordering::Release);
        }
        let spawned = std::thread::Builder::new()
            .name("load-app-icons".to_owned())
            .spawn(move || {
                let read = moonframe_core::read_app_icons(&bg_roots);
                let changed = install_app_folders(generation, read);
                let wakers = {
                    let mut slot = STARTUP_WAKERS
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    STARTUP_LOADING.store(false, Ordering::Release);
                    slot.take().unwrap_or_default()
                };
                if changed {
                    for wake in wakers {
                        wake();
                    }
                }
            });
        if spawned.is_err() {
            STARTUP_LOADING.store(false, Ordering::Release);
            *STARTUP_WAKERS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            set_app_folders(roots);
        }
    }
    #[cfg(test)]
    let _ = roots;
}

/// The most bytes of folder icons parsed (and leaked, as Rune keeps its
/// icons for good) in a run: past it, an edited icon keeps the version
/// drawn until the app starts again, so edits can't grow memory without
/// end.
const MAX_PARSED_BYTES: usize = 16 * 1024 * 1024;
static PARSED_BYTES: AtomicUsize = AtomicUsize::new(0);

/// As the app reloads: reads and parses the folders' icons on a thread of
/// their own, then wakes every window if they changed, so no frame waits on
/// the files. (Not in a test build, as [`load_app_folders`].)
pub(crate) fn reload_app_folders(roots: Roots, wakers: Vec<rune::Waker>) {
    #[cfg(not(test))]
    {
        let generation = next_generation();
        std::thread::spawn(move || {
            let read = moonframe_core::read_app_icons(&roots);
            if install_app_folders(generation, read) {
                for wake in wakers {
                    wake();
                }
            }
        });
    }
    #[cfg(test)]
    let _ = (roots, wakers);
}

enum ParseError {
    Invalid,
    Budget,
}

/// `data` as the icon `name`, leaked as Rune keeps its icons: rejected
/// without spending [`PARSED_BYTES`] when it is no SVG this backend draws,
/// or when the run has parsed its [`MAX_PARSED_BYTES`].
fn parse(name: &str, data: &[u8]) -> Result<&'static Icon, ParseError> {
    let text = std::str::from_utf8(data).map_err(|_| ParseError::Invalid)?;
    let (view, shapes) = body(text).ok_or(ParseError::Invalid)?;
    let cost = data.len().max(shapes.len()).saturating_add(name.len());
    if PARSED_BYTES
        .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
            let next = used.checked_add(cost)?;
            (next <= MAX_PARSED_BYTES).then_some(next)
        })
        .is_err()
    {
        tracing::warn!("icon `{name}`: edited too often in this run; restart to draw it anew");
        return Err(ParseError::Budget);
    }
    Ok(&*Box::leak(Box::new(Icon {
        name: Box::leak(name.to_owned().into_boxed_str()),
        view,
        body: Box::leak(shapes.into_boxed_str()),
    })))
}

#[derive(rust_embed::RustEmbed)]
#[folder = "../../assets/icons"]
#[include = "*.svg"]
struct Ours;

#[derive(rust_embed::RustEmbed)]
#[folder = "icons"]
#[include = "*.svg"]
struct Lucide;

/// What Lucide sets once on `<svg>`; Rune reads these on each shape.
const INHERITED: &[&str] = &[
    "fill",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
];
/// Maximum XML nodes parsed for a single icon.
const MAX_ICON_NODES: u32 = 4096;

thread_local! {
    /// Rune keeps `&'static` icons, so each name is parsed and leaked once;
    /// there are as many as `moonframe_core::ICONS`.
    static PARSED: RefCell<HashMap<&'static str, Option<&'static Icon>>> = RefCell::default();
}

fn source(file: &str) -> Option<Cow<'static, [u8]>> {
    Ours::get(file)
        .or_else(|| Lucide::get(file))
        .map(|found| found.data)
}

/// Converts a `polygon` or `polyline`'s `points` attribute into an SVG path `d`.
fn polygon_path(points_attr: &str, closed: bool) -> String {
    let numbers: Vec<&str> = points_attr
        .split([' ', ','])
        .filter(|number| !number.is_empty())
        .collect();
    let mut d = String::new();
    let (points, _) = numbers.as_chunks::<2>();
    for (index, [x, y]) in points.iter().enumerate() {
        let verb = if index == 0 {
            'M'
        } else {
            'L'
        };
        d.push_str(&format!("{verb}{x} {y} "));
    }
    if closed {
        d.push('Z');
    }
    d.trim_end().to_owned()
}

fn write_escaped_attr(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out.push('"');
}

/// Serializes only parsed shape and `<g>` elements inside `parent`, carrying
/// root attributes onto each shape and turning `polygon`/`polyline` into
/// `<path>` elements. Comments, text, unknown tags, and anything outside the
/// root `<svg>` are never emitted.
fn emit_children(parent: roxmltree::Node<'_, '_>, carried: &[(&str, &str)], out: &mut String) {
    for node in parent.children() {
        if !node.is_element() {
            continue;
        }
        let tag = node.tag_name().name();
        match tag {
            "g" => {
                out.push_str("<g");
                for attr in node.attributes() {
                    if attr.namespace().is_none() {
                        write_escaped_attr(out, attr.name(), attr.value());
                    }
                }
                out.push('>');
                emit_children(node, carried, out);
                out.push_str("</g>");
            },
            "path" | "rect" | "circle" | "ellipse" | "line" => {
                out.push('<');
                out.push_str(tag);
                for &(name, value) in carried {
                    if node.attribute(name).is_none() {
                        write_escaped_attr(out, name, value);
                    }
                }
                for attr in node.attributes() {
                    if attr.namespace().is_none() {
                        write_escaped_attr(out, attr.name(), attr.value());
                    }
                }
                out.push_str("/>");
            },
            "polygon" | "polyline" => {
                let d = polygon_path(
                    node.attribute("points").unwrap_or_default(),
                    tag == "polygon",
                );
                out.push_str("<path");
                for &(name, value) in carried {
                    if node.attribute(name).is_none() {
                        write_escaped_attr(out, name, value);
                    }
                }
                for attr in node.attributes() {
                    if attr.namespace().is_none() && attr.name() != "points" {
                        write_escaped_attr(out, attr.name(), attr.value());
                    }
                }
                write_escaped_attr(out, "d", &d);
                out.push_str("/>");
            },
            _ => {},
        }
    }
}

/// The shapes inside `svg`, parsed as XML so single quotes work and comments
/// or markup outside the root can never be smuggled in, each carrying what the
/// root set for them.
fn body(svg: &str) -> Option<(f32, String)> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_ICON_NODES,
        ..roxmltree::ParsingOptions::default()
    };
    let doc = roxmltree::Document::parse_with_options(svg, options).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return None;
    }
    let size = root
        .attribute("viewBox")
        .and_then(|view| view.split_whitespace().nth(2)?.parse().ok())
        .unwrap_or(24.);
    let carried: Vec<(&str, &str)> = INHERITED
        .iter()
        .filter_map(|&name| Some((name, root.attribute(name)?)))
        .collect();
    let mut shapes = String::with_capacity(svg.len());
    emit_children(root, &carried, &mut shapes);
    (!shapes.is_empty()).then_some((size, shapes))
}

/// The icon `name`, parsed on first use; `None` when no SVG has it. An app
/// icon is the app folders' own, read as they loaded, else
/// [`moonframe_core::MISSING_APP_ICON`]: drawing never waits on a file.
pub(crate) fn icon(name: &IconName) -> Option<&'static Icon> {
    let key = match name.bundled() {
        Some(bundled) => bundled,
        // A host's assets are GPUI's alone: an app icon here is the app
        // folders', else the placeholder it would be were the host missing it.
        None => {
            let folder = (FOLDER_ICONS.read().ok())
                .and_then(|kept| kept.icons.get(name.name()).map(|(_, icon)| *icon));
            if folder.is_some() {
                return folder;
            }
            moonframe_core::MISSING_APP_ICON
        },
    };
    PARSED.with_borrow_mut(|parsed| {
        *parsed.entry(key).or_insert_with(|| {
            let data = source(&format!("{key}.svg"))?;
            let (view, shapes) = body(std::str::from_utf8(&data).ok()?)?;
            Some(&*Box::leak(Box::new(Icon {
                name: key,
                view,
                body: Box::leak(shapes.into_boxed_str()),
            })))
        })
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Held by each test that sets the app's folders, a map the process
    /// shares, so two never replace each other's.
    static FOLDERS: Mutex<()> = Mutex::new(());

    #[test]
    fn every_icon_name_has_an_svg() {
        let missing: Vec<&str> = moonframe_core::ICONS
            .iter()
            .copied()
            .filter(|name| source(&format!("{name}.svg")).is_none())
            .collect();
        assert!(missing.is_empty(), "no SVG for {missing:?}");
    }

    #[test]
    fn polygons_and_polylines_become_paths() {
        let (_, shapes) =
            body(r#"<svg><polygon points="1 2, 3 4 5 6"/><polyline points="7,8 9,10"/></svg>"#)
                .unwrap();
        assert_eq!(
            shapes,
            r#"<path d="M1 2 L3 4 L5 6 Z"/><path d="M7 8 L9 10"/>"#
        );
    }

    #[test]
    fn single_quotes_and_trailing_comments_are_handled_safely() {
        let (view, shapes) = body(
            "<svg viewBox='0 0 16 16' fill='none' stroke='currentColor'><path d='M2 2h20'/></svg>",
        )
        .unwrap();
        assert!((view - 16.).abs() < f32::EPSILON);
        assert_eq!(
            shapes,
            r#"<path fill="none" stroke="currentColor" d="M2 2h20"/>"#
        );
        // A trailing comment containing `</svg` and markup must never leak into `shapes`.
        let (_, shapes) = body(
            r#"<svg viewBox="0 0 24 24"><path d="M0 0"/></svg><!--x<image href="y.png"/>z</svg w-->"#,
        )
        .unwrap();
        assert_eq!(shapes, r#"<path d="M0 0"/>"#);
    }

    #[test]
    fn every_icon_draws_every_shape_it_has() {
        for name in moonframe_core::ICONS {
            let data = source(&format!("{name}.svg")).unwrap();
            let (_, shapes) = body(std::str::from_utf8(&data).unwrap()).unwrap();
            assert!(!shapes.contains("<poly"), "{name} keeps a shape Rune drops");
        }
    }

    #[test]
    fn shapes_carry_what_the_root_set() {
        let svg = r#"<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2"><path d="M1 1"/></svg>"#;
        let (view, shapes) = body(svg).unwrap();
        assert!((view - 16.).abs() < f32::EPSILON);
        assert!(shapes.contains(r#"<path fill="none" stroke="currentColor" stroke-width="2" d="#));
    }

    #[test]
    fn an_app_folders_icon_is_drawn_and_a_missing_one_is_the_placeholder() {
        let _folders = FOLDERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let folder = tempfile::tempdir().unwrap();
        let icons = folder.path().join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(
            icons.join("app-rune-share.svg"),
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="currentColor"><circle cx="12" cy="12" r="10"/></svg>"#,
        )
        .unwrap();
        set_app_folders(&Roots::new([folder.path().to_owned()]));
        let shipped = icon(&IconName::new("app-rune-share").unwrap()).unwrap();
        assert_eq!(shipped.name, "app-rune-share");
        assert!(shipped.body.contains("circle"));
        let missing = icon(&IconName::new("app-rune-unshipped").unwrap()).unwrap();
        assert_eq!(missing.name, moonframe_core::MISSING_APP_ICON);
        // Edited, and reloaded: drawn anew, read as the folders loaded.
        std::fs::write(
            icons.join("app-rune-share.svg"),
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="currentColor"><rect x="2" y="2" width="20" height="20"/></svg>"#,
        )
        .unwrap();
        set_app_folders(&Roots::new([folder.path().to_owned()]));
        let edited = icon(&IconName::new("app-rune-share").unwrap()).unwrap();
        assert!(!std::ptr::eq(edited, shipped));
        assert!(!edited.body.contains("circle"), "{}", edited.body);
    }

    #[test]
    fn a_malformed_folder_icon_is_passed_over_never_a_crash() {
        let _folders = FOLDERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Whatever the file holds, reading it never panics.
        for broken in [
            "</svg><svg>",
            "<svg",
            "<svg></svg",
            "</svg>",
            "",
            "<svg>\u{0}",
        ] {
            let _ = body(broken);
        }
        assert!(body("</svg><svg>").is_none());
        let folder = tempfile::tempdir().unwrap();
        let icons = folder.path().join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(icons.join("app-rune-broken.svg"), "</svg><svg>").unwrap();
        set_app_folders(&Roots::new([folder.path().to_owned()]));
        let drawn = icon(&IconName::new("app-rune-broken").unwrap()).unwrap();
        assert_eq!(drawn.name, moonframe_core::MISSING_APP_ICON);
    }

    #[test]
    fn rejected_icons_do_not_spend_the_parsed_allowance() {
        let _folders = FOLDERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = PARSED_BYTES.load(Ordering::Acquire);
        // Self-closing `<svg/>` passes XML validation but has no body for Rune,
        // and broken/non-UTF-8 bytes are rejected outright: none may charge PARSED_BYTES.
        for bad in [
            b"<svg/>".as_slice(),
            b"</svg><svg>".as_slice(),
            b"\xff\xfe".as_slice(),
            b"<svg".as_slice(),
        ] {
            for _ in 0..8 {
                assert!(matches!(
                    parse("app-bad-budget", bad),
                    Err(ParseError::Invalid)
                ));
            }
        }
        assert_eq!(PARSED_BYTES.load(Ordering::Acquire), before);
    }

    #[test]
    fn an_older_reload_never_overwrites_newer_icons() {
        let _folders = FOLDERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let older_gen = next_generation();
        let newer_gen = next_generation();
        let older: BTreeMap<String, Result<Arc<[u8]>, String>> = [(
            "app-rune-order".to_owned(),
            Ok(Arc::from(
                br#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8"/></svg>"#.as_slice(),
            )),
        )]
        .into();
        let newer: BTreeMap<String, Result<Arc<[u8]>, String>> = [(
            "app-rune-order".to_owned(),
            Ok(Arc::from(
                br#"<svg viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20"/></svg>"#
                    .as_slice(),
            )),
        )]
        .into();
        let before = version();
        assert!(!install_app_folders(older_gen, older.clone()));
        assert_eq!(version(), before);
        assert!(install_app_folders(newer_gen, newer.clone()));
        let after = version();
        assert!(after > before);
        let drawn = icon(&IconName::new("app-rune-order").unwrap()).unwrap();
        assert!(drawn.body.contains("rect"), "{}", drawn.body);
        assert!(!install_app_folders(older_gen, older));
        assert_eq!(version(), after);
        let drawn = icon(&IconName::new("app-rune-order").unwrap()).unwrap();
        assert!(drawn.body.contains("rect"), "{}", drawn.body);
        // Unchanged reload returns false and keeps version steady so an idle window is not woken.
        let same_gen = next_generation();
        assert!(!install_app_folders(same_gen, newer));
        assert_eq!(version(), after);
    }
}
