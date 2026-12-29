//! An app's icon from the user's icon theme, as freedesktop.org's Icon Theme
//! Specification has it: PNGs and SVGs of many sizes, in folders the theme's
//! `index.theme` lists.

use {
    crate::{apps::Found, system::SIDE},
    resvg::{
        tiny_skia::{Pixmap, Transform},
        usvg::{Options, Tree},
    },
    std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
        sync::OnceLock,
    },
};

/// What every theme falls back on.
const COMMON: &str = "hicolor";

pub(crate) fn icon(app: &Found) -> Option<Vec<u8>> {
    let file = if app.picture.starts_with('/') {
        PathBuf::from(&app.picture)
    } else {
        static THEMES: OnceLock<Vec<Size>> = OnceLock::new();
        find(
            THEMES.get_or_init(|| sizes(&bases(), &theme())),
            &app.picture,
        )?
    };
    drawn(&file)
}

/// The folders icon themes are in.
fn bases() -> Vec<PathBuf> {
    let own = std::env::home_dir().map(|home| home.join(".icons"));
    own.into_iter()
        .chain(super::data().into_iter().map(|folder| folder.join("icons")))
        .filter(|folder| folder.is_dir())
        .collect()
}

/// The theme the user chose: GNOME's setting, which others follow, or KDE's.
fn theme() -> String {
    let setting = || {
        let said = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "icon-theme"])
            .output()
            .ok()?;
        let name = String::from_utf8(said.stdout).ok()?;
        Some(name.trim().trim_matches('\'').to_owned())
    };
    let kde = || {
        let file = std::env::home_dir()?.join(".config/kdeglobals");
        let text = fs::read_to_string(file).ok()?;
        section(&text, "[Icons]")
            .find(|(key, _)| *key == "Theme")
            .map(|(_, name)| name.to_owned())
    };
    let on_kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|name| name.contains("KDE"));
    let name = if on_kde {
        kde()
    } else {
        setting()
    };
    // Named in a path.
    name.filter(|name| !name.is_empty() && !name.contains('/'))
        .unwrap_or_else(|| COMMON.to_owned())
}

/// A folder of icons and the size they are for.
struct Size {
    folder: PathBuf,
    side: u32,
    any: bool,
}

/// The folders of `theme`, of those it inherits, then the common ones, each
/// theme's best size first.
fn sizes(bases: &[PathBuf], theme: &str) -> Vec<Size> {
    let mut themes = vec![theme.to_owned()];
    let mut all = Vec::new();
    let mut at = 0;
    // Themes can inherit one another: each is taken once.
    loop {
        let Some(theme) = themes.get(at).cloned() else {
            // After all the others, those that cannot be read included.
            if themes.iter().any(|theme| theme == COMMON) {
                break;
            }
            themes.push(COMMON.to_owned());
            continue;
        };
        at += 1;
        let Some(index) = bases
            .iter()
            .find_map(|base| fs::read_to_string(base.join(&theme).join("index.theme")).ok())
        else {
            continue;
        };
        let head = |wanted: &str| {
            section(&index, "[Icon Theme]")
                .find(|(key, _)| *key == wanted)
                .map_or("", |(_, value)| value)
        };
        if theme != COMMON {
            for parent in head("Inherits").split(',').map(str::trim) {
                if !parent.is_empty() && parent != COMMON && !themes.iter().any(|t| t == parent) {
                    themes.push(parent.to_owned());
                }
            }
        }
        let mut found: Vec<Size> = head("Directories")
            .split(',')
            .chain(head("ScaledDirectories").split(','))
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .flat_map(|name| of_folder(&index, bases, &theme, name))
            .collect();
        found.sort_by_key(|size| size.rank());
        all.extend(found);
    }
    // Loose ones, from before there were themes.
    all.push(Size {
        folder: PathBuf::from("/usr/share/pixmaps"),
        side: SIDE,
        any: false,
    });
    all
}

fn of_folder(index: &str, bases: &[PathBuf], theme: &str, name: &str) -> Vec<Size> {
    let (mut side, mut scale, mut any, mut apps) = (0, 1, false, true);
    for (key, value) in section(index, &format!("[{name}]")) {
        match key {
            "Size" => side = value.parse().unwrap_or_default(),
            "Scale" => scale = value.parse().unwrap_or(1),
            "Type" => any = value == "Scalable",
            "Context" => apps = value.eq_ignore_ascii_case("applications"),
            _ => {},
        }
    }
    if !apps {
        return Vec::new();
    }
    bases
        .iter()
        .map(|base| base.join(theme).join(name))
        .filter(|folder| folder.is_dir())
        .map(|folder| Size {
            folder,
            side: side * scale,
            any,
        })
        .collect()
}

impl Size {
    /// The closest at or above what is shown, then those drawn at any size,
    /// then smaller ones, the largest first.
    fn rank(&self) -> u32 {
        if self.any {
            return 1000;
        }
        if self.side >= SIDE {
            return self.side.min(999);
        }
        2000 - self.side
    }
}

fn find(sizes: &[Size], name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains('/') {
        return None;
    }
    // Some write the file's ending too.
    let name = name
        .strip_suffix(".png")
        .or_else(|| name.strip_suffix(".svg"))
        .unwrap_or(name);
    sizes.iter().find_map(|size| {
        ["png", "svg"]
            .map(|kind| size.folder.join(format!("{name}.{kind}")))
            .into_iter()
            .find(|file| file.is_file())
    })
}

/// `file` as a PNG: one as it is, or an SVG drawn.
fn drawn(file: &Path) -> Option<Vec<u8>> {
    let kind = file.extension()?.to_str()?.to_lowercase();
    let bytes = fs::read(file).ok()?;
    match kind.as_str() {
        "png" => Some(bytes),
        "svg" => {
            let tree = Tree::from_data(&bytes, &Options::default()).ok()?;
            let size = tree.size();
            let scale = SIDE as f32 / size.width().max(size.height());
            let mut pixels = Pixmap::new(SIDE, SIDE)?;
            resvg::render(
                &tree,
                Transform::from_scale(scale, scale),
                &mut pixels.as_mut(),
            );
            // Nothing drawn is worse than the usual tile.
            let blank = pixels.data().iter().all(|part| *part == 0);
            (!blank).then(|| pixels.encode_png().ok()).flatten()
        },
        _ => None,
    }
}

/// The keys of `text` under `title`.
fn section<'a>(text: &'a str, title: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    text.lines()
        .map(str::trim)
        .skip_while(move |line| *line != title)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>"#;

    fn put(base: &Path, name: &str, text: &str) {
        let file = base.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn the_best_size_of_the_closest_theme_is_found() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        put(
            base,
            "Mine/index.theme",
            "[Icon Theme]\nInherits=Mine,hicolor\nDirectories=16/apps,any/apps,16/actions\n\
             [16/apps]\nSize=16\n[any/apps]\nSize=16\nType=Scalable\n\
             [16/actions]\nSize=16\nContext=Actions\n",
        );
        put(
            base,
            "hicolor/index.theme",
            "[Icon Theme]\nDirectories=48/apps,128/apps\n[48/apps]\nSize=48\n[128/apps]\nSize=128\n",
        );
        for file in [
            "Mine/16/apps/a.png",
            "Mine/any/apps/a.svg",
            "Mine/16/actions/act.png",
            "hicolor/48/apps/b.png",
            "hicolor/128/apps/b.png",
            "hicolor/48/apps/a.png",
        ] {
            put(base, file, "");
        }
        let sizes = sizes(&[base.to_owned()], "Mine");
        let found =
            |name| find(&sizes, name).map(|file| file.strip_prefix(base).unwrap().to_owned());
        assert_eq!(found("a").unwrap(), Path::new("Mine/any/apps/a.svg"));
        assert_eq!(found("b.png").unwrap(), Path::new("hicolor/128/apps/b.png"));
        assert_eq!(found("act"), None);
        assert_eq!(found("../a"), None);

        // The common one is there for a theme that is not, and for one that
        // takes after it.
        put(base, "Child/index.theme", "[Icon Theme]\nInherits=Gone\n");
        for theme in ["Gone", "Child"] {
            let sizes = super::sizes(&[base.to_owned()], theme);
            let found = find(&sizes, "a").unwrap();
            assert_eq!(found, base.join("hicolor/48/apps/a.png"), "{theme}");
        }
    }

    #[test]
    fn an_svg_is_drawn_as_a_png() {
        let root = tempfile::tempdir().unwrap();
        put(root.path(), "a.svg", SVG);
        let png = drawn(&root.path().join("a.svg")).unwrap();
        let pixels = Pixmap::decode_png(&png).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (SIDE, SIDE));
        assert_eq!(pixels.pixel(60, 60).unwrap().red(), 255);
        put(root.path(), "b.svg", &SVG.replace("red", "none"));
        assert_eq!(drawn(&root.path().join("b.svg")), None);
    }
}
