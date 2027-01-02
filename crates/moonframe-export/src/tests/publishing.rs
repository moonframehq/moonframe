use super::*;

/// An image, and the folder it is to be published in.
fn desk() -> (TempDir, Image, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let image = Image::fake(folder.path(), b"new");
    let to = folder.path().join("Sales.dmg");
    (folder, image, to)
}

fn told(path: &Path) -> Digest {
    digest(path).unwrap().unwrap()
}

#[test]
fn a_new_file_never_takes_the_place_of_another() {
    let (_folder, image, to) = desk();
    fs::write(&to, "theirs").unwrap();
    assert!(matches!(
        publish(&image, &to, &Grant::New),
        Err(Error::Changed)
    ));
    assert_eq!(fs::read(&to).unwrap(), b"theirs");
    // The image is still there for another place.
    let other = to.with_file_name("Other.dmg");
    publish(&image, &other, &Grant::New).unwrap();
    assert_eq!(told(&other), image.digest());
}

#[test]
fn a_grant_replaces_only_the_file_it_was_given_for() {
    let (_folder, image, to) = desk();
    fs::write(&to, "old").unwrap();
    let grant = Grant::Replace(told(&to));
    fs::write(&to, "another export").unwrap();
    assert!(matches!(publish(&image, &to, &grant), Err(Error::Changed)));
    assert_eq!(fs::read(&to).unwrap(), b"another export");
    publish(&image, &to, &Grant::Replace(told(&to))).unwrap();
    assert_eq!(fs::read(&to).unwrap(), b"new");
}

#[test]
fn one_that_went_meanwhile_is_made_again() {
    let (_folder, image, to) = desk();
    fs::write(&to, "old").unwrap();
    let grant = Grant::Replace(told(&to));
    fs::remove_file(&to).unwrap();
    publish(&image, &to, &grant).unwrap();
    assert_eq!(told(&to), image.digest());
}

#[test]
fn a_crash_after_the_rename_is_recognized_and_before_it_too() {
    let (folder, image, to) = desk();
    // What is written down before the rename.
    let verified = image.digest();
    assert_eq!(digest(&to).unwrap(), None, "it never was published");
    publish(&image, &to, &Grant::New).unwrap();
    // The app dies here: the image is never dropped.
    std::mem::forget(image);
    assert_eq!(digest(&to).unwrap(), Some(verified));
    drop(folder);
}

#[test]
fn a_destination_that_is_away_is_no_empty_one() {
    let (folder, image, to) = desk();
    let away = folder.path().join("disk");
    fs::create_dir(&away).unwrap();
    let there = away.join("Sales.dmg");
    assert_eq!(digest(&there).unwrap(), None);
    fs::remove_dir(&away).unwrap();
    assert!(matches!(digest(&there), Err(Error::Io { .. })));
    assert!(matches!(
        publish(&image, &there, &Grant::New),
        Err(Error::Io { .. })
    ));
    publish(&image, &to, &Grant::New).unwrap();
}

#[test]
fn a_folder_or_a_link_is_not_written_over() {
    let (folder, image, to) = desk();
    fs::create_dir(&to).unwrap();
    assert!(publish(&image, &to, &Grant::New).is_err());
    #[cfg(unix)]
    {
        let (own, link) = (folder.path().join("own"), folder.path().join("link"));
        fs::write(&own, "own").unwrap();
        std::os::unix::fs::symlink(&own, &link).unwrap();
        assert!(publish(&image, &link, &Grant::New).is_err());
        assert_eq!(fs::read(&own).unwrap(), b"own");
    }
    let _ = folder;
}
