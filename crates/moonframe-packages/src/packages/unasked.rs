//! The plugins whose tools the agents of the user's chats may use without
//! asking, as the user says on each plugin's page of the Plugins window:
//! `plugin-tools.toml` in the app's own folder, by the plugins' ids. None
//! until they say so, and a plugin that is removed starts over.

use {
    super::{List, plugins},
    moonframe_core::Roots,
    serde::{Deserialize, Serialize},
    std::{
        collections::BTreeSet,
        fs,
        io::ErrorKind,
        path::{Path, PathBuf},
    },
};

/// The file they are kept in.
pub const UNASKED_FILE: &str = "plugin-tools.toml";

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    #[serde(default)]
    unasked: BTreeSet<String>,
}

/// The ids kept in `own`.
pub(super) fn read(own: &Path) -> Result<BTreeSet<String>, String> {
    let path = own.join(UNASKED_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let kept: Kept =
        toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(kept.unasked)
}

/// [`read`], or none where that can't be read: agents then ask.
pub(super) fn read_or_none(own: &Path) -> BTreeSet<String> {
    read(own).unwrap_or_else(|problem| {
        tracing::warn!("agents ask before every plugin's tools: {problem}");
        BTreeSet::new()
    })
}

/// Keeps whether agents may use the tools of the plugin `id` unasked.
pub(super) fn set(own: &Path, id: &str, unasked: bool) -> Result<(), String> {
    let mut kept = read(own)?;
    let changed = if unasked {
        kept.insert(id.to_owned())
    } else {
        kept.remove(id)
    };
    if !changed {
        return Ok(());
    }
    let text = toml::to_string(&Kept { unasked: kept }).map_err(|error| error.to_string())?;
    let body = format!("# Written by the Plugins window.\n\n{text}");
    let (path, temp) = (
        own.join(UNASKED_FILE),
        own.join(format!(".{UNASKED_FILE}.tmp")),
    );
    fs::create_dir_all(own)
        .and_then(|()| fs::write(&temp, body))
        .and_then(|()| fs::rename(&temp, &path))
        .map_err(|error| {
            let _ = fs::remove_file(&temp);
            format!("{}: {error}", path.display())
        })
}

/// `roots`, of the app whose own folder is `own` and which ships `on` turned
/// on, with what the user said of each plugin's tools.
pub(crate) fn apply(roots: Roots, own: &Path, on: &[PathBuf]) -> Roots {
    let kept = read_or_none(own);
    if kept.is_empty() {
        return roots;
    }
    let list = List::read(own).unwrap_or_default();
    let installed = (list.package.iter())
        .filter(|(id, entry)| entry.enabled && kept.contains(*id))
        .map(|(id, entry)| entry.folder(own, id));
    let shipped = (on.iter())
        .filter(|folder| plugins::shipped_id(folder).is_some_and(|id| kept.contains(&id)))
        .cloned();
    installed
        .chain(shipped)
        .fold(roots, |roots, folder| roots.unasking(&folder))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::packages};

    fn plugin(dir: &Path, name: &str) -> PathBuf {
        let folder = dir.join(name);
        fs::create_dir_all(folder.join("mods").join(name)).unwrap();
        fs::write(
            folder.join("mods").join(name).join("main.luau"),
            "return mod {}",
        )
        .unwrap();
        folder
    }

    #[test]
    fn only_the_plugins_the_user_said_so_of_go_unasked() {
        let dir = tempfile::tempdir().unwrap();
        // A link is kept by its real path.
        let real = dir.path().canonicalize().unwrap();
        let own = real.join("own");
        let (brain, other) = (plugin(&real, "brain"), plugin(&real, "other"));
        let ships = plugin(&real, "memories");
        for folder in [&brain, &other] {
            packages::link(&own, folder.to_str().unwrap(), &|_| Ok(())).unwrap();
        }
        let laid = || {
            let layers = [brain.clone(), other.clone(), ships.clone()];
            let roots = Roots::with_packages(real.join("app"), layers, None);
            let roots = apply(roots, &own, std::slice::from_ref(&ships));
            [&brain, &other, &ships].map(|folder| roots.is_unasked(folder))
        };
        assert_eq!(laid(), [false, false, false]);
        plugins::set_unasked(&own, "local/brain", true).unwrap();
        plugins::set_unasked(&own, "bundled/memories", true).unwrap();
        assert_eq!(laid(), [true, false, true]);
        let listed = plugins::installed_with(&own, std::slice::from_ref(&ships)).unwrap();
        let unasked: Vec<&str> = (listed.iter())
            .filter(|one| one.unasked)
            .map(|one| one.id.as_str())
            .collect();
        assert_eq!(unasked, ["local/brain", "bundled/memories"]);

        // Off and on it stays; gone and back it is asked about again.
        plugins::set_enabled(&own, "local/brain", false).unwrap();
        assert_eq!(laid(), [false, false, true]);
        plugins::set_enabled(&own, "local/brain", true).unwrap();
        assert_eq!(laid(), [true, false, true]);
        plugins::remove(&own, "local/brain").unwrap();
        packages::link(&own, brain.to_str().unwrap(), &|_| Ok(())).unwrap();
        assert_eq!(laid(), [false, false, true]);
        plugins::set_unasked(&own, "bundled/memories", false).unwrap();
        assert_eq!(laid(), [false, false, false]);
    }

    #[test]
    fn a_plugin_stays_while_its_choice_cannot_be_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().canonicalize().unwrap();
        let own = real.join("own");
        let brain = plugin(&real, "brain");
        packages::link(&own, brain.to_str().unwrap(), &|_| Ok(())).unwrap();
        plugins::set_unasked(&own, "local/brain", true).unwrap();
        // The file can be read, not written.
        let temp = own.join(format!(".{UNASKED_FILE}.tmp"));
        fs::create_dir(&temp).unwrap();
        assert!(plugins::remove(&own, "local/brain").is_err());
        assert!(
            List::read(&own)
                .unwrap()
                .package
                .contains_key("local/brain")
        );
        fs::remove_dir(&temp).unwrap();
        plugins::remove(&own, "local/brain").unwrap();
        assert!(read(&own).unwrap().is_empty());
    }

    #[test]
    fn a_file_that_cannot_be_read_lets_nothing_through() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(UNASKED_FILE), "unasked = 'local/brain'").unwrap();
        assert!(read_or_none(dir.path()).is_empty());
        // Nor is it written over.
        assert!(set(dir.path(), "local/brain", true).is_err());
    }
}
