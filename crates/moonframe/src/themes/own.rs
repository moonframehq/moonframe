//! The user's own themes: Ghostty theme files in a `themes` folder beside
//! `settings.toml`, each named as its file is.

use {
    super::{DEFAULT, Scheme, omarchy},
    std::{
        fs,
        io::Read as _,
        path::{Path, PathBuf},
        sync::{PoisonError, RwLock},
    },
};

/// The folder's name, beside `settings.toml`.
const FOLDER: &str = "themes";
/// A theme file is under 1 KiB; anything far larger is something else.
const MAX_BYTES: u64 = 64 * 1024;

/// A theme file's name and text.
type File = (String, String);

/// The files as last read, and their schemes. Those are leaked, since a
/// `Scheme` lives as long as the app: only when a file has changed.
static CURRENT: RwLock<(Vec<File>, &'static [Scheme])> = RwLock::new((Vec::new(), &[]));

/// The user's themes, by name without regard to case.
pub(crate) fn current() -> &'static [Scheme] {
    CURRENT.read().unwrap_or_else(PoisonError::into_inner).1
}

/// Reads the theme files beside each of `settings`, and returns whether any
/// changed. The first folder with a name wins, as for the settings.
pub(crate) fn load(settings: &[PathBuf]) -> bool {
    let files = read(settings);
    let mut current = CURRENT.write().unwrap_or_else(PoisonError::into_inner);
    if current.0 == files {
        return false;
    }
    *current = (files.clone(), Vec::leak(parse(files)));
    true
}

fn read(settings: &[PathBuf]) -> Vec<File> {
    let mut files: Vec<File> = Vec::new();
    for folder in settings.iter().filter_map(|path| path.parent()) {
        // Most people have none.
        let Ok(entries) = fs::read_dir(folder.join(FOLDER)) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name.starts_with('.') || files.iter().any(|(taken, _)| *taken == name) {
                continue;
            }
            if let Some(text) = text(&entry.path()) {
                files.push((name, text));
            }
        }
    }
    files.sort_by_cached_key(|(name, _)| (name.to_lowercase(), name.clone()));
    files
}

/// What a theme file says; `None` for a folder, a pipe, or a file too large
/// to be a theme.
fn text(path: &Path) -> Option<String> {
    let known = fs::metadata(path).ok()?;
    if !known.is_file() || known.len() > MAX_BYTES {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES).read_to_string(&mut text))
        .inspect_err(|error| tracing::warn!("theme {}: {error}", path.display()))
        .ok()?;
    Some(text)
}

fn parse(files: Vec<File>) -> Vec<Scheme> {
    files
        .into_iter()
        .filter(|(name, _)| {
            let taken = name == DEFAULT || name == omarchy::NAME;
            if taken {
                tracing::warn!("theme {name}: that name is taken; rename the file");
            }
            !taken
        })
        .filter_map(|(name, text)| {
            let mut scheme = Scheme::parse("", &text)
                .inspect_err(|error| tracing::warn!("theme {name}: {error}"))
                .ok()?;
            scheme.name = name.leak();
            Some(scheme)
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const DAWN: &str = "background = #fff8f0\nforeground = #202020\npalette = 4=#3050c0\n";

    #[test]
    fn the_files_beside_the_settings_are_themes_by_their_names() {
        let home = tempfile::tempdir().unwrap();
        let settings: Vec<PathBuf> = ["profile", "user"]
            .map(|folder| home.path().join(folder).join("settings.toml"))
            .into();
        assert!(read(&settings).is_empty(), "no folder is no themes");

        let write = |file: &str, text: &str| {
            let path = home.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("user/themes/zed", DAWN);
        write("user/themes/My Dawn", "background = #000000");
        write("profile/themes/My Dawn", DAWN);
        write("user/themes/.DS_Store", "");
        write("user/themes/nested/file", DAWN);
        write("user/themes/huge", &"#\n".repeat(MAX_BYTES as usize));
        write("user/themes/README", "Not a theme.");
        write("user/themes/Default", DAWN);

        let schemes = parse(read(&settings));
        let names: Vec<&str> = schemes.iter().map(|scheme| scheme.name).collect();
        assert_eq!(names, ["My Dawn", "zed"]);
        // The profile's stands before the user's.
        assert_eq!(schemes[0].background, 0xfff8f0);
        assert!(!schemes[0].dark());
    }
}
