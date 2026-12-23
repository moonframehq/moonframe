//! Which mod has a name now. An agent's window is `window-7` for its folder,
//! and once that folder is gone the next window may get the number, so what
//! the user let the first one read is kept with its folder, not its name.
//! And which mod may answer for the user: none that runs a package's code.

use {
    moonframe_connections::shared,
    moonframe_core::{Roots, SHELL, entries::Entries},
    moonframe_packages::paths::Folders,
    std::{
        fs,
        path::{Path, PathBuf},
        sync::OnceLock,
        time::UNIX_EPOCH,
    },
};

/// Where the app's files come from, once its connections are served.
static APP: OnceLock<(Folders, Entries)> = OnceLock::new();

/// Has the app's connections tell its mods apart by where they are.
pub(crate) fn tell_parts_apart(folders: &Folders, entries: &Entries) {
    let (folders, entries) = (folders.clone(), entries.clone());
    let _ = APP.set((folders.clone(), entries.clone()));
    shared().identify_parts(move |name| identity(&folders, &entries, name));
}

/// Whether a card of the mod `asker` may answer for the user, as the
/// `connections` provider in the folder `provider` says it may. It reads the
/// disk: never on the main thread.
pub(crate) fn may_answer(provider: &Path, asker: &str) -> bool {
    (APP.get()).is_some_and(|(folders, entries)| {
        answers_for_the_user(&entries.apply(folders.roots()), provider, asker)
    })
}

/// Both come with the app or are the user's own, and no package has put a
/// component of its own in place of one the asker may draw: that one would
/// speak in the asker's name.
fn answers_for_the_user(roots: &Roots, provider: &Path, asker: &str) -> bool {
    let main = if asker == SHELL {
        roots.file("main.luau")
    } else {
        roots.mod_candidates(asker).into_iter().next()
    };
    roots.in_app_layer(provider)
        && main.is_some_and(|main| roots.in_app_layer(&main))
        && !roots.package_replaces_component()
}

fn identity(folders: &Folders, entries: &Entries, name: &str) -> Option<String> {
    let roots = entries.apply(folders.roots());
    // The highest layer's, which is the one that runs: a mod laid over
    // another is not the one that was allowed.
    let main = if name == SHELL {
        roots.file("main.luau")
    } else {
        roots.mod_candidates(name).into_iter().next()
    }?;
    let folder = main.parent()?;
    // What the app ships comes back in a new folder with each update. An
    // agent does not write there, unless the app runs from the user's own.
    let own = |folder: &Path| {
        folders
            .user
            .as_deref()
            .is_some_and(|user| folder.starts_with(user))
    };
    let ships = |root: &PathBuf| folder.starts_with(root);
    if !own(folder) && folders.shipped().iter().any(ships) {
        return Some(folder.display().to_string());
    }
    Some(format!("{} {}", folder.display(), made(folder)?))
}

/// What a folder made again at the same path does not share with the first:
/// its number on the disk, and when it was made. Files written in it, or
/// taken out of it, change neither.
fn made(folder: &Path) -> Option<String> {
    let found = fs::metadata(folder).ok()?;
    let since = (found.created().ok())
        .and_then(|made| made.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |made| made.as_nanos());
    #[cfg(unix)]
    let number = {
        use std::os::unix::fs::MetadataExt as _;
        format!("{}:{}", found.dev(), found.ino())
    };
    #[cfg(not(unix))]
    let number = "";
    Some(format!("{number}:{since}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, moonframe_core::Replaces};

    fn write(folder: &Path) {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("main.luau"), "return mod {}").unwrap();
    }

    #[test]
    fn a_window_stays_itself_as_it_is_edited_and_a_later_one_is_another() {
        let (app, user) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write(&app.path().join("mods/files"));
        let folders = Folders {
            builtin: app.path().to_owned(),
            host: None,
            user: Some(user.path().to_owned()),
            profile: None,
            bundled: None,
        };
        let which = |name: &str| identity(&folders, &Entries::default(), name);
        assert_eq!(which("window-7"), None);
        let window = user.path().join("mods/window-7");
        write(&window);
        let first = which("window-7").unwrap();
        fs::write(window.join("more.luau"), "return {}").unwrap();
        fs::remove_file(window.join("main.luau")).unwrap();
        write(&window);
        assert_eq!(which("window-7").as_ref(), Some(&first));
        // Kept aside, so the disk can't give the new one its number.
        fs::rename(&window, user.path().join("old")).unwrap();
        write(&window);
        assert_ne!(which("window-7").unwrap(), first);

        // The app's own keeps its name through an update of the app; one of
        // the user's over it is another.
        let own = which("files").unwrap();
        fs::rename(app.path().join("mods"), app.path().join("before")).unwrap();
        write(&app.path().join("mods/files"));
        assert_eq!(which("files").as_ref(), Some(&own));
        write(&user.path().join("mods/files"));
        assert_ne!(which("files").unwrap(), own);
    }

    #[test]
    fn nothing_a_package_brings_answers_for_the_user() {
        let (app, package) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write(app.path());
        write(&app.path().join("mods/chat"));
        write(&package.path().join("mods/other"));
        let component = |folder: &Path, name: &str| {
            fs::create_dir_all(folder.join("components")).unwrap();
            fs::write(folder.join("components").join(name), "").unwrap();
        };
        component(app.path(), "button.luau");
        component(package.path(), "tree.luau");
        let roots = Roots::with_packages(app.path().to_owned(), [package.path().to_owned()], None);
        let own = app.path().join("providers/connections");
        let theirs = package.path().join("providers/connections");
        assert!(answers_for_the_user(&roots, &own, SHELL));
        assert!(answers_for_the_user(&roots, &own, "chat"));
        // Its provider names who may answer, or its mod is named.
        assert!(!answers_for_the_user(&roots, &theirs, SHELL));
        assert!(!answers_for_the_user(&roots, &own, "other"));
        assert!(!answers_for_the_user(&roots, &own, "gone"));
        // Its button would press itself inside the shell.
        component(package.path(), "button.luau");
        assert!(answers_for_the_user(&roots, &own, SHELL), "it is not used");
        let agreed = Replaces::These(["button".to_owned()].into());
        let roots = roots.replacing(package.path(), &agreed);
        assert!(!answers_for_the_user(&roots, &own, SHELL));
    }
}
