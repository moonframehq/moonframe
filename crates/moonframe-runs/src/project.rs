//! What a session worked on, by the folder it ran in: its repository's name,
//! the same for every worktree of it.

use std::path::{Component, Path};

/// Where agents that Moonframe's own apps run work.
fn profile(cwd: &Path) -> Option<&str> {
    let parts: Vec<&str> = names(cwd);
    let at = parts
        .windows(2)
        .position(|pair| matches!(pair, ["moonframe", "profiles"]))?;
    parts.get(at + 2).copied()
}

fn names(path: &Path) -> Vec<&str> {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect()
}

/// Whether an app on Moonframe runs it: that app lists it itself.
pub(crate) fn own(cwd: &str) -> bool {
    profile(Path::new(cwd)).is_some()
}

pub(crate) fn project(cwd: &str, home: &Path) -> String {
    let path = Path::new(cwd);
    if let Some(app) = profile(path) {
        return app_name(app);
    }
    if path == home {
        return "Home".to_owned();
    }
    path.ancestors()
        .take_while(|folder| *folder != home)
        .find_map(repository)
        .or_else(|| gone(path))
        .or_else(|| name(path))
        .unwrap_or_else(|| "Other".to_owned())
}

/// The same for a folder on another computer, by its path alone: nothing here
/// says what is in it.
pub(crate) fn elsewhere(cwd: &str) -> String {
    let cwd = cwd.replace('\\', "/");
    let path = Path::new(&cwd);
    if let Some(app) = profile(path) {
        return app_name(app);
    }
    if matches!(
        names(path)[..],
        ["Users" | "home", _] | ["root"] | [_, "Users", _]
    ) {
        return "Home".to_owned();
    }
    gone(path)
        .or_else(|| name(path))
        .unwrap_or_else(|| "Other".to_owned())
}

fn app_name(app: &str) -> String {
    let mut letters = app.chars();
    let first = letters.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(letters).collect()
}

fn name(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// The name of the repository checked out in `folder`, if one is.
fn repository(folder: &Path) -> Option<String> {
    let git = folder.join(".git");
    let kind = std::fs::symlink_metadata(&git).ok()?;
    if kind.is_dir() {
        return name(folder);
    }
    // A worktree's says where its own folder in the repository's is:
    // `gitdir: /code/app/.git/worktrees/fix`. A pipe would never answer.
    if !kind.is_file() || kind.len() > 4096 {
        return None;
    }
    let text = std::fs::read_to_string(&git).ok()?;
    let to = Path::new(text.strip_prefix("gitdir:")?.trim());
    let main = to
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == ".git"))
        .and_then(Path::parent);
    main.and_then(name).or_else(|| name(folder))
}

/// A worktree that was removed, by the ways of the tools that make them:
/// `…/worktrees/<repository>/<branch>` and `<repository>/.claude/worktrees/…`.
fn gone(path: &Path) -> Option<String> {
    let parts = names(path);
    let at = parts.iter().rposition(|part| *part == "worktrees")?;
    if at >= 2 && parts[at - 1] == ".claude" {
        return Some(parts[at - 2].to_owned());
    }
    (parts.len() > at + 2).then(|| parts[at + 1].to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn worktrees_are_their_repository() {
        let home = tempfile::tempdir().unwrap();
        let main = home.path().join("code/app");
        std::fs::create_dir_all(main.join(".git/worktrees/fix")).unwrap();
        std::fs::create_dir_all(main.join("src")).unwrap();
        let tree = home.path().join("trees/fix");
        std::fs::create_dir_all(&tree).unwrap();
        let to = main.join(".git/worktrees/fix");
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", to.display())).unwrap();
        let of = |path: &Path| project(&path.to_string_lossy(), home.path());
        assert_eq!(of(&main), "app");
        assert_eq!(of(&main.join("src")), "app");
        assert_eq!(of(&tree), "app");
        assert_eq!(of(home.path()), "Home");
        assert_eq!(of(&home.path().join("notes")), "notes");
    }

    #[test]
    fn removed_worktrees_still_say_whose_they_were() {
        let home = Path::new("/nobody");
        let of = |path: &str| project(path, home);
        assert_eq!(of("/nobody/.herdr/worktrees/moon/quiet-1"), "moon");
        assert_eq!(of("/nobody/code/moon/.claude/worktrees/x"), "moon");
        assert_eq!(
            of("/nobody/.config/moonframe/profiles/simple/mods/window-3"),
            "Simple"
        );
        assert!(own("/nobody/.config/moonframe/profiles/simple/mods"));
        assert_eq!(of("/"), "Other");
    }

    #[test]
    fn a_folder_elsewhere_is_known_by_its_path() {
        for (cwd, project) in [
            ("/home/me/.herdr/worktrees/moon/quiet-1", "moon"),
            ("/home/me/code/moon", "moon"),
            ("/home/me", "Home"),
            ("/Users/me", "Home"),
            ("/root", "Home"),
            (r"C:\Users\me", "Home"),
            (r"C:\Users\me\code\moon", "moon"),
            ("/home/me/.config/moonframe/profiles/simple/ideas", "Simple"),
            ("", "Other"),
        ] {
            assert_eq!(elsewhere(cwd), project, "{cwd}");
        }
    }
}
