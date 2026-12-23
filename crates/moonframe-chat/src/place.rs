//! `cwd = "user:mods/<name>"`, in `[settings]` or a `start`: chats that work in a folder of the user's
//! own files over the app (`~/.config/moonframe/profiles/<app>/mods`), for an
//! app whose agent changes its window. Agents may let edits in their own
//! folder through without asking. Naming one mod's folder keeps outside of that
//! the providers, which run as the user, and every other mod's name: providers
//! grant rights by name, and a mod may be written under any.

use {
    moonframe_providers::Editable,
    std::path::{Component, Path, PathBuf},
};

/// What a `cwd` in the user's folder over the app starts with.
pub(crate) const USER: &str = "user:";

/// Numbers tried, when others take them at the same time.
const TRIES: u32 = 64;

/// The folder `cwd` (`user:<path>`) names, made if it is missing. A path
/// ending in `*` (`user:mods/window-*`) is a new folder with the next free
/// number there. Making it is what takes the number, so two windows, or two
/// apps, starting a chat at once never get the same one.
pub(crate) fn own(cwd: &str, editable: Option<&Editable>) -> Result<PathBuf, String> {
    let inner = Path::new(cwd.strip_prefix(USER).unwrap_or(cwd));
    if !inner
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(format!(
            "`cwd = \"{cwd}\"`: a path inside the user's folder, with no `..`"
        ));
    }
    // The highest of the user's folders is the running app's own.
    let user = editable
        .and_then(|editable| {
            editable
                .layers
                .iter()
                .rev()
                .find(|(role, _)| role == "user")
        })
        .map(|(_, folder)| folder)
        .ok_or_else(|| format!("`cwd = \"{cwd}\"`: this app runs without a user's folder"))?;
    let folder = user.join(inner);
    if let Some(stem) = numbered(cwd) {
        return next(folder.parent().unwrap_or(user), stem);
    }
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    Ok(folder)
}

/// The user's folder over the app, given `folder`, which [`own`] made of
/// `cwd` in it; None where a `cwd` names no place there.
pub(crate) fn user(cwd: &str, folder: &Path) -> Option<PathBuf> {
    let inner = Path::new(cwd.strip_prefix(USER)?);
    let user = folder.ancestors().nth(inner.components().count())?;
    Some(user.to_owned())
}

/// What comes before the number in a `cwd` that asks for the next one:
/// `window-` in `user:mods/window-*`.
fn numbered(cwd: &str) -> Option<&str> {
    let stem = cwd.strip_prefix(USER)?.strip_suffix('*')?;
    Some(stem.rsplit('/').next().unwrap_or(stem))
}

/// `context` as the agent gets it: where it names the folder `cwd` asked
/// for (`window-*`), the one it got.
pub(crate) fn named(context: String, cwd: &str, folder: &Path) -> String {
    match (numbered(cwd), folder.file_name()) {
        (Some(stem), Some(name)) => context.replace(&format!("{stem}*"), &name.to_string_lossy()),
        _ => context,
    }
}

/// `cwd` with links followed, when it is one mod's folder in the user's
/// files over the app.
pub(crate) fn window(cwd: &Path, editable: &Editable) -> Option<PathBuf> {
    let (_, user) = editable
        .layers
        .iter()
        .rev()
        .find(|(role, _)| role == "user")?;
    let mods = user.join("mods").canonicalize().ok()?;
    let cwd = cwd.canonicalize().ok()?;
    (cwd.parent() == Some(&mods)).then_some(cwd)
}

/// Whether `cwd` is a window's folder there.
pub(crate) fn is_window(cwd: &Path, editable: Option<&Editable>) -> bool {
    editable.is_some_and(|editable| window(cwd, editable).is_some())
}

/// Makes the folder `<stem><n>` in `parent`, past every number there.
fn next(parent: &Path, stem: &str) -> Result<PathBuf, String> {
    let failed = |error: std::io::Error| format!("{}: {error}", parent.display());
    std::fs::create_dir_all(parent).map_err(failed)?;
    let last = std::fs::read_dir(parent)
        .map_err(failed)?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()?.strip_prefix(stem)?.parse::<u32>().ok()
        })
        .max()
        .unwrap_or(0);
    for number in 1..=TRIES {
        let folder = parent.join(format!("{stem}{}", last.saturating_add(number)));
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            // Taken since the folder was read.
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {},
            Err(error) => return Err(failed(error)),
        }
    }
    Err(format!("{}: no free number", parent.display()))
}

/// `path` with `~` as the user's folder.
pub(crate) fn expand(path: &str, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ if path == "~" => home.map(Path::to_path_buf).unwrap_or_default(),
        _ => PathBuf::from(path),
    }
}

/// The git repository holding the app the provider folder `dir` is in.
pub(crate) fn repository(dir: &Path) -> Option<PathBuf> {
    let start = dir.join("..").join("..");
    let start = std::path::absolute(&start).unwrap_or(start);
    let start = start.canonicalize().unwrap_or(start);
    start
        .ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_path_buf)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn chats_work_in_the_running_apps_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profiles/simple");
        let editable = Editable {
            layers: vec![
                ("toolbox".to_owned(), dir.path().join("app")),
                ("user".to_owned(), dir.path().to_owned()),
                ("app".to_owned(), dir.path().join("simple")),
                ("user".to_owned(), profile.clone()),
            ],
            ..Editable::default()
        };
        let folder = own("user:mods", Some(&editable)).unwrap();
        assert_eq!(folder, profile.join("mods"));
        assert!(folder.is_dir());
        let one = own("user:mods/window-1", Some(&editable)).unwrap();
        assert_eq!(one, profile.join("mods/window-1"));
        assert!(one.is_dir());
        for outside in ["user:../other", "user:/etc", "user:mods/../.."] {
            assert!(own(outside, Some(&editable)).is_err(), "{outside}");
        }
        assert!(own("user:mods", None).is_err());
    }
    #[test]
    fn a_numbered_folder_is_nobody_elses() {
        let dir = tempfile::tempdir().unwrap();
        let editable = Editable {
            layers: vec![("user".to_owned(), dir.path().to_owned())],
            ..Editable::default()
        };
        let mods = dir.path().join("mods");
        // A window kept from an earlier run, and what is no number of ours.
        for kept in ["window-4", "window-old", "windowless", "9"] {
            std::fs::create_dir_all(mods.join(kept)).unwrap();
        }
        let editable = &editable;
        let mut taken: Vec<PathBuf> = std::thread::scope(|scope| {
            let starts: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| own("user:mods/window-*", Some(editable)).unwrap()))
                .collect();
            starts
                .into_iter()
                .map(|start| start.join().unwrap())
                .collect()
        });
        taken.sort();
        let count = taken.len();
        taken.dedup();
        assert_eq!(taken.len(), count);
        assert!(taken.iter().all(|folder| folder.is_dir()));
        assert!(taken.contains(&mods.join("window-5")));
        assert!(!taken.contains(&mods.join("window-4")));
        let brief = named(
            "write window-*/main.luau, window-* only".to_owned(),
            "user:mods/window-*",
            &mods.join("window-5"),
        );
        assert_eq!(brief, "write window-5/main.luau, window-5 only");
        // Without a number asked for, a brief is as it was written.
        let plain = named("a *".to_owned(), "user:mods/a", &mods.join("a"));
        assert_eq!(plain, "a *");
    }
}
