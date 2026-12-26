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
