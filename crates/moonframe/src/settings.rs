//! What the app remembers between runs: `settings.toml` in the user's
//! folder, or the profile's. Only the keys the app writes are touched;
//! others stay.

use std::{
    fs,
    io::{ErrorKind, Write as _},
    path::Path,
};

#[path = "settings/config.rs"]
pub(crate) mod config;

/// The theme picked before light and dark kept one each: read once, to
/// carry it over.
pub(crate) const THEME: &str = "theme";
/// The theme light windows show, and the one dark windows show.
pub(crate) const LIGHT_THEME: &str = "light_theme";
pub(crate) const DARK_THEME: &str = "dark_theme";
/// `system`, `light` or `dark`.
pub(crate) const APPEARANCE: &str = "appearance";
/// How Inspect measures: `off`, `redlines`, `rulers`, `box` or `between`.
pub(crate) const INSPECT_MEASURE: &str = "inspect_measure";
/// The key that picks an element for the feedback dialog, named as `keys`
/// name keys; `""` for none.
pub(crate) const INSPECT_SHORTCUT: &str = "inspect_shortcut";
/// The page zoom, 0.8 to 2.
pub(crate) const ZOOM: &str = "zoom";

/// The text saved under `key`, if any.
pub(crate) fn get(path: &Path, key: &str) -> Option<String> {
    value(path, key)?.as_str().map(str::to_owned)
}

/// The number saved under `key`, if any.
pub(crate) fn number(path: &Path, key: &str) -> Option<f64> {
    match value(path, key)? {
        toml::Value::Float(number) => Some(number),
        toml::Value::Integer(number) => Some(number as f64),
        _ => None,
    }
}

fn value(path: &Path, key: &str) -> Option<toml::Value> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!("cannot read {}: {error}", path.display());
            return None;
        },
    };
    match text.parse::<toml::Table>() {
        Ok(mut table) => table.remove(key),
        Err(error) => {
            tracing::warn!("{}: {error}", path.display());
            None
        },
    }
}

/// Saves each `(key, value)`, keeping the other keys.
pub(crate) fn save(path: &Path, entries: &[(&str, &str)]) -> Result<(), String> {
    let entries = entries
        .iter()
        .map(|(key, value)| (*key, toml::Value::from(*value)));
    save_values(path, entries)
}

/// Saves the number `value` under `key`, keeping the other keys.
pub(crate) fn save_number(path: &Path, key: &str, value: f64) -> Result<(), String> {
    save_values(path, [(key, toml::Value::Float(value))])
}

fn save_values<'a>(
    path: &Path,
    entries: impl IntoIterator<Item = (&'a str, toml::Value)>,
) -> Result<(), String> {
    update(path, |table| {
        for (key, value) in entries {
            table.insert(key.to_owned(), value);
        }
        Ok(())
    })
}

pub(crate) fn read_table(path: &Path) -> Result<toml::Table, String> {
    let table = match fs::read_to_string(path) {
        Ok(text) => text
            .parse::<toml::Table>()
            .map_err(|error| format!("{}: {error}", path.display()))?,
        Err(error) if error.kind() == ErrorKind::NotFound => toml::Table::new(),
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    Ok(table)
}

pub(crate) fn update(
    path: &Path,
    edit: impl FnOnce(&mut toml::Table) -> Result<(), String>,
) -> Result<(), String> {
    // Preserve links to a shared dotfile and use its real lock path.
    let target;
    let path = if path.is_symlink() {
        target = path
            .canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        &target
    } else {
        path
    };
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    fs::create_dir_all(folder).map_err(failed)?;
    // Lock a stable sibling: replacing settings.toml changes its file identity.
    // The CLI, interactive saves and configuration imports all enter here.
    let guard = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("toml.lock"))
        .map_err(failed)?;
    guard.lock().map_err(failed)?;
    let mut table = read_table(path)?;
    edit(&mut table)?;
    let mut next = tempfile::NamedTempFile::new_in(folder).map_err(failed)?;
    next.write_all(table.to_string().as_bytes())
        .map_err(failed)?;
    next.persist(path).map_err(|error| failed(error.error))?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        crate::settings::{
            APPEARANCE, THEME, ZOOM, get, number, read_table, save, save_number, update,
        },
        std::fs,
    };

    #[cfg(unix)]
    #[test]
    fn settings_updates_preserve_a_link_to_a_shared_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("shared.toml");
        let link = dir.path().join("settings.toml");
        fs::write(&file, "other = true").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        save(&link, &[(APPEARANCE, "dark")]).unwrap();
        assert!(link.is_symlink());
        assert_eq!(get(&file, APPEARANCE).as_deref(), Some("dark"));
        assert!(read_table(&file).unwrap()["other"].as_bool().unwrap());
    }

    #[test]
    fn concurrent_settings_updates_keep_each_others_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let start = std::sync::Barrier::new(3);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                update(&path, |table| {
                    table.insert("config".into(), toml::Value::Table(toml::Table::new()));
                    Ok(())
                })
                .unwrap();
            });
            scope.spawn(|| {
                start.wait();
                save(&path, &[(APPEARANCE, "light")]).unwrap();
            });
            start.wait();
            save_number(&path, ZOOM, 1.25).unwrap();
        });
        let table = read_table(&path).unwrap();
        assert!(table["config"].is_table());
        assert_eq!(table[APPEARANCE].as_str(), Some("light"));
        assert_eq!(table[ZOOM].as_float(), Some(1.25));
    }

    #[test]
    fn settings_are_saved_beside_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/settings.toml");
        assert_eq!(get(&path, THEME), None);
        save(&path, &[(THEME, "Gruvbox Dark")]).unwrap();
        assert_eq!(get(&path, THEME).as_deref(), Some("Gruvbox Dark"));

        fs::write(&path, "other = 1\ntheme = \"Nord\"\n").unwrap();
        save(&path, &[(APPEARANCE, "dark"), (THEME, "Dracula")]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("other = 1"), "{text}");
        assert_eq!(get(&path, THEME).as_deref(), Some("Dracula"));
        assert_eq!(get(&path, APPEARANCE).as_deref(), Some("dark"));

        save_number(&path, ZOOM, 1.25).unwrap();
        assert_eq!(number(&path, ZOOM), Some(1.25));
        assert_eq!(get(&path, ZOOM), None, "a number is no text");
        fs::write(&path, "zoom = 2\n").unwrap();
        assert_eq!(number(&path, ZOOM), Some(2.));

        fs::write(&path, "theme = [").unwrap();
        assert_eq!(get(&path, THEME), None);
        assert!(save(&path, &[(THEME, "Nord")]).is_err());
    }
}
