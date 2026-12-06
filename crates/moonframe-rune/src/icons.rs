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
        path::PathBuf,
        sync::RwLock,
    },
};

/// The app icons the app's folders ship, by name, as the app loads and
/// reloads.
static FOLDER_ICONS: RwLock<BTreeMap<String, PathBuf>> = RwLock::new(BTreeMap::new());

/// Takes the app icons `roots`' folders ship.
pub(crate) fn set_app_folders(roots: &Roots) {
    let files = moonframe_core::app_icon_files(roots);
    if let Ok(mut icons) = FOLDER_ICONS.write() {
        *icons = files;
    }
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
    let close = svg.rfind("</svg")?;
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
/// icon is the app folders' own, else [`moonframe_core::MISSING_APP_ICON`].
pub(crate) fn icon(name: &IconName) -> Option<&'static Icon> {
    // A host's assets are GPUI's alone: an app icon here is the app
    // folders', else the placeholder it would be were the host missing it.
    let folder = name.bundled().is_none().then(|| {
        let icons = FOLDER_ICONS.read().ok()?;
        icons.get(name.name()).cloned()
    });
    let (key, file): (&str, _) = match (name.bundled(), folder.flatten()) {
        (Some(bundled), _) => (bundled, None),
        (None, Some(file)) => (name.name(), Some(file)),
        (None, None) => (moonframe_core::MISSING_APP_ICON, None),
    };
    PARSED.with_borrow_mut(|parsed| {
        if let Some(found) = parsed.get(key) {
            return *found;
        }
        // Each name is leaked once, as the icon is.
        let key: &'static str = Box::leak(key.to_owned().into_boxed_str());
        *parsed.entry(key).or_insert_with(|| {
            let data = match &file {
                Some(file) => Cow::Owned(std::fs::read(file).ok()?),
                None => source(&format!("{key}.svg"))?,
            };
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
    }
}
