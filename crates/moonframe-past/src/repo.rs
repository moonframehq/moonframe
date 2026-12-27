//! Which project a chat's folder is of: its repository, so that all the
//! worktrees of one are the same, and those that are gone.

use {
    crate::elsewhere::Host,
    std::{
        env, fs,
        path::{Component, Path, PathBuf},
    },
};

/// A project: the folder that tells it from others, and its name. Both are
/// empty for a chat that is of none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Repo {
    pub(crate) key: String,
    pub(crate) name: String,
}

impl Repo {
    fn at(folder: &Path) -> Self {
        let name = folder.file_name().unwrap_or(folder.as_os_str());
        let name = name.to_string_lossy();
        Self {
            key: folder.to_string_lossy().into_owned(),
            // A bare repository's.
            name: name.strip_suffix(".git").unwrap_or(&name).to_owned(),
        }
    }
}

/// The project of a chat had in `cwd`, for the user whose home is `home`.
pub(crate) fn of(cwd: &str, home: &Path) -> Repo {
    // Windows takes either separator, and a repository has one key.
    let (cwd, home) = (plain(Path::new(cwd)), plain(home));
    let cwd = cwd.as_path();
    // The home folder may be a repository itself, of settings.
    let above = |folder: &&Path| home.starts_with(folder);
    let mut folders = cwd.ancestors().take_while(|folder| !above(folder));
    if let Some(repo) = folders.find_map(root) {
        return Repo::at(&repo);
    }
    if above(&cwd) || !cwd.is_absolute() {
        return Repo::default();
    }
    if let Some(all) = worktrees(cwd) {
        // One that is left tells whose the others were.
        let left = fs::read_dir(all).into_iter().flatten().flatten();
        let repo = left.take(200).find_map(|one| root(&one.path()));
        return Repo::at(repo.as_deref().unwrap_or(all));
    }
    if temporary(cwd) {
        return Repo::default();
    }
    Repo::at(cwd)
}

/// The project of a chat had in `cwd` on `host`, whose folders can't be looked
/// at: told by the path alone, and never one of this computer's.
pub(crate) fn there(cwd: &str, host: &Host) -> Repo {
    let path = plain(Path::new(cwd));
    if Path::new(&host.home).starts_with(&path) || temporary(&path) || !cwd.starts_with('/') {
        return Repo::default();
    }
    let repo = Repo::at(worktrees(&path).unwrap_or(&path));
    Repo {
        key: format!("{}:{}", host.id, repo.key),
        name: format!("{} on {}", repo.name, host.name),
    }
}

/// The repository `folder` is the top of; the main one, for a worktree.
fn root(folder: &Path) -> Option<PathBuf> {
    let git = folder.join(".git");
    let kind = fs::metadata(&git).ok()?;
    if kind.is_dir() {
        return Some(folder.to_owned());
    }
    // A pipe would wait for its writer.
    if !kind.is_file() || kind.len() > 4096 {
        return None;
    }
    let text = fs::read_to_string(&git).ok()?;
    // It may be told from the folder it is in.
    let told = plain(&folder.join(text.trim().strip_prefix("gitdir:")?.trim()));
    let main = told
        .parent()
        .filter(|parent| parent.ends_with("worktrees"))
        .and_then(Path::parent);
    // A submodule's is a repository of its own.
    let Some(main) = main else {
        return Some(folder.to_owned());
    };
    if main.ends_with(".git") {
        return main.parent().map(Path::to_owned);
    }
    Some(main.to_owned())
}

/// `path` without its `..`, as it is written: what it names may be gone.
fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            },
            Component::CurDir => {},
            part => plain.push(part),
        }
    }
    plain
}

/// `…/worktrees/<repository>`, for a folder in it.
fn worktrees(cwd: &Path) -> Option<&Path> {
    cwd.ancestors().skip(1).find(|folder| {
        folder
            .parent()
            .is_some_and(|parent| parent.ends_with("worktrees"))
    })
}

fn temporary(cwd: &Path) -> bool {
    let known = [
        "/tmp",
        "/private/tmp",
        "/var/folders",
        "/private/var/folders",
    ];
    known.iter().any(|folder| cwd.starts_with(folder)) || cwd.starts_with(env::temp_dir())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn name(cwd: &Path, home: &Path) -> String {
        of(cwd.to_str().unwrap(), home).name
    }

    #[test]
    fn a_repository_s_worktrees_are_all_one_project() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let main = home.join("code/shop");
        fs::create_dir_all(main.join(".git/worktrees/one")).unwrap();
        fs::create_dir_all(main.join("web/src")).unwrap();
        let all = home.join(".herdr/worktrees/shop");
        fs::create_dir_all(all.join("one")).unwrap();
        let told = format!("gitdir: {}\n", main.join(".git/worktrees/one").display());
        fs::write(all.join("one/.git"), told).unwrap();
        // Git may be told to write it from the worktree.
        fs::create_dir_all(all.join("near")).unwrap();
        let told = "gitdir: ../../../../code/shop/.git/worktrees/near\n";
        fs::write(all.join("near/.git"), told).unwrap();

        let shop = of(main.to_str().unwrap(), home);
        assert_eq!(shop.name, "shop");
        for cwd in [
            main.join("web/src"),
            main.join("gone/since"),
            all.join("one"),
            all.join("near"),
            all.join("one/web"),
            all.join("removed"),
        ] {
            assert_eq!(of(cwd.to_str().unwrap(), home), shop, "{cwd:?}");
        }
        // None of its worktrees is left to say more than the name.
        let gone = home.join(".herdr/worktrees/old/branch");
        assert_eq!(name(&gone, home), "old");
    }

    #[test]
    fn a_submodule_and_a_plain_folder_are_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let sub = home.join("shop/vendor/lib");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join(".git"), "gitdir: ../../.git/modules/lib").unwrap();
        assert_eq!(name(&sub, &home), "lib");
    }

    #[test]
    fn the_home_folder_and_temporary_ones_are_of_no_project() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        // One with its settings in a repository.
        fs::create_dir_all(home.join(".git")).unwrap();
        for cwd in [
            home.as_path(),
            Path::new("/"),
            Path::new("/tmp/x"),
            Path::new("x"),
        ] {
            assert_eq!(of(cwd.to_str().unwrap(), &home), Repo::default(), "{cwd:?}");
        }
        // Windows has no absolute path without a drive.
        let notes = if cfg!(windows) {
            "C:/srv/notes"
        } else {
            "/srv/notes"
        };
        assert_eq!(name(Path::new(notes), &home), "notes");
    }
}
