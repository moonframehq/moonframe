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

/// The folder `cwd` (`user:<path>`) names, made if it is missing.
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
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    Ok(folder)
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
}
