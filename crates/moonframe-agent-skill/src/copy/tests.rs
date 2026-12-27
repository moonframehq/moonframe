use super::*;

/// A skill of two files, and where a copy of it goes.
fn skill() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app/build");
    fs::create_dir_all(source.join("more")).unwrap();
    fs::write(source.join("SKILL.md"), "one").unwrap();
    fs::write(source.join("more/luau.md"), "two").unwrap();
    let target = dir.path().join("home/.claude/skills/build");
    (dir, source, target)
}

fn beside_it(target: &Path) -> Vec<String> {
    let entries = fs::read_dir(target.parent().unwrap()).unwrap();
    entries
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn it_is_copied_replaced_and_removed_whole() {
    let (_dir, source, target) = skill();
    assert_eq!(find(&target), Found::Missing);
    install(&source, &target, "1.2.0").unwrap();
    assert_eq!(find(&target), Found::Installed("1.2.0".to_owned()));
    assert_eq!(
        fs::read_to_string(target.join("more/luau.md")).unwrap(),
        "two"
    );

    fs::remove_dir_all(source.join("more")).unwrap();
    install(&source, &target, "1.3.0").unwrap();
    assert_eq!(find(&target), Found::Installed("1.3.0".to_owned()));
    assert!(!target.join("more").exists());
    assert_eq!(beside_it(&target), ["build"]);

    // What the Finder adds is no edit.
    fs::write(target.join(IGNORED), "x").unwrap();
    remove(&target).unwrap();
    assert_eq!(find(&target), Found::Missing);
    assert!(beside_it(&target).is_empty());
}

#[test]
fn an_edited_copy_is_never_touched() {
    let (_dir, source, target) = skill();
    install(&source, &target, "1.2.0").unwrap();
    for (file, text) in [("SKILL.md", "mine"), ("notes.md", "added")] {
        fs::write(target.join(file), text).unwrap();
        assert_eq!(find(&target), Found::Yours);
        assert!(install(&source, &target, "1.3.0").is_err());
        assert!(remove(&target).is_err());
        assert_eq!(fs::read_to_string(target.join(file)).unwrap(), text);
        fs::remove_dir_all(&target).unwrap();
        install(&source, &target, "1.2.0").unwrap();
    }
}

#[test]
fn a_folder_of_another_is_never_touched() {
    let (_dir, source, target) = skill();
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("SKILL.md"), "theirs").unwrap();
    assert_eq!(find(&target), Found::Yours);
    assert!(install(&source, &target, "1.2.0").is_err());
    assert!(remove(&target).is_err());
    assert_eq!(
        fs::read_to_string(target.join("SKILL.md")).unwrap(),
        "theirs"
    );
}

#[cfg(unix)]
#[test]
fn a_link_is_the_users() {
    use std::os::unix::fs::symlink;
    let (dir, source, target) = skill();
    let real = dir.path().join("dotfiles/build");
    fs::create_dir_all(real.parent().unwrap()).unwrap();
    install(&source, &real, "1.2.0").unwrap();
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    symlink(&real, &target).unwrap();
    assert_eq!(find(&target), Found::Yours);
    assert!(remove(&target).is_err());
    assert_eq!(find(&real), Found::Installed("1.2.0".to_owned()));

    // One put inside a copy makes it an edited one.
    symlink(dir.path(), real.join("link")).unwrap();
    assert_eq!(find(&real), Found::Yours);
}

fn aside(target: &Path, what: &str) -> PathBuf {
    prepare(target).unwrap();
    beside(target, what).unwrap()
}

/// An edit saved after the first look, as while the new copy is written.
#[test]
fn an_edit_saved_during_an_update_goes_back() {
    let (_dir, source, target) = skill();
    install(&source, &target, "1.2.0").unwrap();
    let fresh = aside(&target, NEW);
    install(&source, &fresh, "1.3.0").unwrap();
    assert_eq!(find(&target), Found::Installed("1.2.0".to_owned()));
    fs::write(target.join("SKILL.md"), "mine").unwrap();
    for fresh in [Some(fresh.as_path()), None] {
        assert!(
            swap(&target, fresh, false)
                .unwrap_err()
                .contains("left alone")
        );
        let text = fs::read_to_string(target.join("SKILL.md")).unwrap();
        assert_eq!(text, "mine");
        assert!(!aside(&target, OLD).exists());
    }
}

/// One saved through a file still open, once the copy was moved aside.
#[test]
fn an_edit_to_the_copy_moved_aside_is_kept() {
    let (_dir, source, target) = skill();
    install(&source, &target, "1.3.0").unwrap();
    let old = aside(&target, OLD);
    install(&source, &old, "1.2.0").unwrap();
    fs::write(old.join("SKILL.md"), "mine").unwrap();
    recover(&target).unwrap();
    let saved = edited(&target).unwrap().join("1/SKILL.md");
    assert_eq!(fs::read_to_string(saved).unwrap(), "mine");
    assert_eq!(find(&target), Found::Installed("1.3.0".to_owned()));
}

#[test]
fn what_a_stopped_run_left_is_finished() {
    let (_dir, source, target) = skill();
    install(&source, &target, "1.2.0").unwrap();
    // Stopped with the copy aside: it goes back.
    fs::rename(&target, aside(&target, OLD)).unwrap();
    for half in [NEW, GONE] {
        fs::create_dir_all(aside(&target, half).join("more")).unwrap();
    }
    recover(&target).unwrap();
    assert_eq!(find(&target), Found::Installed("1.2.0".to_owned()));
    assert_eq!(beside_it(&target), ["build"]);
    // Stopped before the old one was deleted: it is.
    install(&source, &aside(&target, OLD), "1.1.0").unwrap();
    recover(&target).unwrap();
    assert_eq!(beside_it(&target), ["build"]);
}

/// Folders of the user's that are named like the app's working one.
#[test]
fn a_working_folder_of_another_is_never_deleted() {
    let (_dir, source, target) = skill();
    let theirs = work(&target).unwrap();
    for name in [NEW, OLD, GONE] {
        fs::create_dir_all(theirs.join(name)).unwrap();
        fs::write(theirs.join(name).join("SKILL.md"), "backup").unwrap();
    }
    assert!(recover(&target).is_err());
    let problem = install(&source, &target, "1.2.0").unwrap_err();
    assert!(problem.contains("is not the app's"), "{problem}");
    for name in [NEW, OLD, GONE] {
        let text = fs::read_to_string(theirs.join(name).join("SKILL.md"));
        assert_eq!(text.unwrap(), "backup");
    }
    // Nor is what they put in the app's own.
    fs::remove_dir_all(&theirs).unwrap();
    prepare(&target).unwrap();
    fs::write(theirs.join("notes.md"), "mine").unwrap();
    install(&source, &target, "1.2.0").unwrap();
    assert!(theirs.join("notes.md").is_file());
}

/// Stopped at any point of a replacement, the user's copy is in its place or
/// among the edited ones, and a skill is installed.
#[test]
fn a_replacement_that_is_stopped_is_finished_or_undone() {
    let (_dir, source, target) = skill();
    install(&source, &target, "1.2.0").unwrap();
    fs::write(target.join("SKILL.md"), "mine").unwrap();
    assert!(install(&source, &target, "1.3.0").is_err());
    let text = |path: &Path| fs::read_to_string(path.join("SKILL.md")).unwrap();

    // Before the new one is in place: undone.
    fs::rename(&target, aside(&target, OLD)).unwrap();
    recover(&target).unwrap();
    assert_eq!(text(&target), "mine");
    // After: finished.
    fs::rename(&target, aside(&target, OLD)).unwrap();
    install(&source, &source.with_file_name("fresh"), "1.3.0").unwrap();
    fs::rename(source.with_file_name("fresh"), &target).unwrap();
    recover(&target).unwrap();
    assert_eq!(text(&target), "one");
    let saved = edited(&target).unwrap();
    assert_eq!(text(&saved.join("1")), "mine");

    // Each one replaced keeps a place of its own.
    fs::write(target.join("SKILL.md"), "mine too").unwrap();
    replace(&source, &target, "1.3.0").unwrap();
    assert_eq!(text(&target), "one");
    assert_eq!(text(&saved.join("1")), "mine");
    assert_eq!(text(&saved.join("2")), "mine too");
    assert!(!work(&target).unwrap().exists());
}
