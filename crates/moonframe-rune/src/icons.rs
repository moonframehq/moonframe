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
        sync::{Arc, RwLock},
    },
};

/// The app icons the app's folders ship, parsed as the app loads and
/// reloads (never as it draws), by name, with the bytes each came from.
static FOLDER_ICONS: RwLock<BTreeMap<String, (Arc<[u8]>, &'static Icon)>> =
    RwLock::new(BTreeMap::new());

/// Reads and parses the app icons `roots`' folders ship, off any frame: an
/// icon whose bytes did not change keeps what was parsed (and leaked) for
/// it, so reloading costs nothing more; an edited one is parsed anew.
pub(crate) fn set_app_folders(roots: &Roots) {
    let Ok(mut kept) = FOLDER_ICONS.write() else {
        return;
    };
    {
        let mut icons = BTreeMap::new();
        for (name, read) in moonframe_core::read_app_icons(roots) {
            let bytes = match read {
                Ok(bytes) => bytes,
                Err(problem) => {
                    tracing::warn!("icon `{name}`: {problem}");
                    continue;
                },
            };
            let parsed = match kept.remove(&name) {
                Some((old, icon)) if old == bytes => Some(icon),
                // Past the budget, the version drawn stays.
                Some((_, icon)) => parse(&name, &bytes).or(Some(icon)),
                None => parse(&name, &bytes),
            };
            match parsed {
                Some(icon) => {
                    icons.insert(name, (bytes, icon));
                },
                None => tracing::warn!("icon `{name}`: not an SVG this backend draws"),
            }
        }
        *kept = icons;
    }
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

/// The most bytes of folder icons parsed (and leaked, as Rune keeps its
/// icons for good) in a run: past it, an edited icon keeps the version
/// drawn until the app starts again, so edits can't grow memory without
/// end.
const MAX_PARSED_BYTES: usize = 16 * 1024 * 1024;
static PARSED_BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// As the app reloads: reads and parses the folders' icons on a thread of
/// their own, then wakes the window to draw them, so no frame waits on the
/// files. (Not in a test build, as [`load_app_folders`].)
pub(crate) fn reload_app_folders(roots: Roots, wake: Option<rune::Waker>) {
    #[cfg(not(test))]
    std::thread::spawn(move || {
        set_app_folders(&roots);
        if let Some(wake) = wake {
            wake();
        }
    });
    #[cfg(test)]
    let _ = (roots, wake);
}

/// `data` as the icon `name`, leaked as Rune keeps its icons: `None` when
/// it is no SVG this backend draws, or the run has parsed its
/// [`MAX_PARSED_BYTES`].
fn parse(name: &str, data: &[u8]) -> Option<&'static Icon> {
    use std::sync::atomic::Ordering;
    let parsed = PARSED_BYTES.fetch_add(data.len(), Ordering::Relaxed);
    if parsed + data.len() > MAX_PARSED_BYTES {
        PARSED_BYTES.fetch_sub(data.len(), Ordering::Relaxed);
        tracing::warn!("icon `{name}`: edited too often in this run; restart to draw it anew");
        return None;
    }
    let (view, shapes) = body(std::str::from_utf8(data).ok()?)?;
    Some(&*Box::leak(Box::new(Icon {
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
const SHAPES: &[&str] = &["path", "rect", "circle", "ellipse", "line"];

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

/// The value of `name` in the tag `tag`.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.find(&format!("{name}=\""))? + name.len() + 2;
    let value = &tag[at..];
    Some(&value[..value.find('"')?])
}

/// `shapes` with each `polygon` and `polyline` as the `path` it draws: Rune's
/// icons have neither, and would leave them out.
fn as_paths(shapes: &str) -> String {
    let mut out = String::with_capacity(shapes.len());
    let mut rest = shapes;
    while let Some(at) = rest.find("<poly") {
        let Some(end) = rest[at..].find('>').map(|end| at + end) else {
            break;
        };
        let tag = &rest[at..end];
        out.push_str(&rest[..at]);
        let closed = tag.starts_with("<polygon");
        let numbers: Vec<&str> = attribute(tag, "points")
            .unwrap_or_default()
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
        out.push_str(&format!("<path d=\"{}\"/", d.trim_end()));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The shapes inside `svg`, each carrying what the root set for them.
fn body(svg: &str) -> Option<(f32, String)> {
    let start = svg.find("<svg")?;
    let end = start + svg[start..].find('>')?;
    let root = &svg[start..end];
    // A closing tag before the root's end is no SVG: refused, never sliced
    // backwards (a package's file may be anything).
    let close = svg.rfind("</svg").filter(|close| *close > end)?;
    let size = attribute(root, "viewBox")
        .and_then(|view| view.split_whitespace().nth(2)?.parse().ok())
        .unwrap_or(24.);
    let carried: String = INHERITED
        .iter()
        .filter_map(|name| Some(format!(" {name}=\"{}\"", attribute(root, name)?)))
        .collect();
    let mut shapes = as_paths(&svg[end + 1..close]);
    for shape in SHAPES {
        shapes = shapes.replace(&format!("<{shape} "), &format!("<{shape}{carried} "));
    }
    Some((size, shapes))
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
                .and_then(|icons| icons.get(name.name()).map(|(_, icon)| *icon));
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
    static FOLDERS: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
        let shapes = as_paths(r#"<polygon points="1 2, 3 4 5 6"/><polyline points="7,8 9,10"/>"#);
        assert_eq!(
            shapes,
            r#"<path d="M1 2 L3 4 L5 6 Z"/><path d="M7 8 L9 10"/>"#
        );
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
}
