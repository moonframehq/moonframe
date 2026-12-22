use super::*;

type Test = Result<(), Box<dyn std::error::Error>>;

fn app(root: &Path) -> io::Result<PathBuf> {
    let source = root.join("source");
    fs::create_dir_all(source.join("mods/tabs"))?;
    fs::write(source.join("main.luau"), "new")?;
    fs::write(source.join("mods/tabs/main.luau"), "tabs")?;
    Ok(source)
}

#[test]
fn the_default_is_the_users_own_folder() -> Test {
    let folder = default_folder(None)?;
    assert!(folder.is_absolute() && folder.ends_with(NAME));
    assert!(!folder.starts_with(env::temp_dir()));
    assert_eq!(default_folder(Some(OsString::new()))?, folder);
    assert_eq!(
        default_folder(Some("/chosen".into()))?,
        Path::new("/chosen")
    );
    Ok(())
}

#[test]
fn a_staged_app_replaces_the_old_copy_whole() -> Test {
    let root = tempfile::tempdir()?;
    let source = app(root.path())?;
    let data = private_folder(&root.path().join("data"))?;
    let staged = stage(&source, &data, "demo", &["session"])?;
    fs::write(staged.join("left-over.luau"), "old")?;
    fs::write(staged.join("main.luau"), "old")?;

    assert_eq!(stage(&source, &data, "demo", &["session"])?, staged);
    assert_eq!(fs::read_to_string(staged.join("main.luau"))?, "new");
    assert_eq!(
        fs::read_to_string(staged.join("mods/tabs/main.luau"))?,
        "tabs"
    );
    assert!(staged.join("providers/session/provider.toml").is_file());
    assert!(!staged.join("left-over.luau").exists());
    let names = fs::read_dir(data.join("apps"))?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<io::Result<Vec<_>>>()?;
    assert_eq!(names, ["demo"], "staging folders are removed");
    Ok(())
}

#[test]
fn a_failed_copy_leaves_the_old_app() -> Test {
    let root = tempfile::tempdir()?;
    let source = app(root.path())?;
    let data = private_folder(&root.path().join("data"))?;
    let staged = stage(&source, &data, "demo", &[])?;
    assert!(stage(&root.path().join("missing"), &data, "demo", &[]).is_err());
    assert_eq!(fs::read_to_string(staged.join("main.luau"))?, "new");
    Ok(())
}

#[test]
fn the_note_is_written_once() -> Test {
    let root = tempfile::tempdir()?;
    let note = root.path().join("note.md");
    create_once(&note, b"first")?;
    create_once(&note, b"second")?;
    assert_eq!(fs::read_to_string(note)?, "first");
    Ok(())
}

#[test]
fn a_note_deleted_after_the_first_session_stays_deleted() -> Test {
    let root = tempfile::tempdir()?;
    let (session, note) = (
        root.path().join("session.json"),
        root.path().join("note.md"),
    );
    seed(&session, &note, b"seed")?;
    assert_eq!(fs::read_to_string(&note)?, "seed");
    fs::write(&session, "{}")?;
    fs::remove_file(&note)?;
    seed(&session, &note, b"seed")?;
    assert!(!note.exists());
    Ok(())
}

#[cfg(unix)]
mod unix {
    use {
        super::*,
        std::os::unix::fs::{PermissionsExt, symlink},
    };

    fn mode(path: &Path) -> io::Result<u32> {
        Ok(fs::metadata(path)?.permissions().mode() & 0o777)
    }

    #[test]
    fn new_folders_and_notes_are_private() -> Test {
        let root = tempfile::tempdir()?;
        let data = private_folder(&root.path().join("above/data"))?;
        create_once(&data.join("note.md"), b"text")?;
        assert_eq!(mode(&data)?, 0o700);
        assert_eq!(mode(&data.join("note.md"))?, 0o600);
        assert_eq!(private_folder(&data)?, data);
        Ok(())
    }

    #[test]
    fn planted_links_are_never_written_through() -> Test {
        let root = tempfile::tempdir()?;
        let source = app(root.path())?;
        let victim = root.path().join("victim");
        fs::create_dir(&victim)?;
        fs::write(victim.join("main.luau"), "mine")?;
        let data = private_folder(&root.path().join("data"))?;

        // A link for one file of the app, then for its whole folder.
        let staged = data.join("apps/demo");
        fs::create_dir_all(&staged)?;
        symlink(victim.join("main.luau"), staged.join("main.luau"))?;
        stage(&source, &data, "demo", &["session"])?;
        assert!(fs::symlink_metadata(staged.join("main.luau"))?.is_file());
        fs::remove_dir_all(&staged)?;
        symlink(&victim, &staged)?;
        stage(&source, &data, "demo", &["session"])?;
        assert!(fs::symlink_metadata(&staged)?.is_dir());

        // A link for the folder of apps.
        fs::remove_dir_all(data.join("apps"))?;
        symlink(&victim, data.join("apps"))?;
        assert!(stage(&source, &data, "demo", &[]).is_err());

        // Links for the note, to a file and to nothing.
        let note = data.join("note.md");
        symlink(victim.join("main.luau"), &note)?;
        create_once(&note, b"text")?;
        fs::remove_file(&note)?;
        symlink(victim.join("new.md"), &note)?;
        create_once(&note, b"text")?;

        assert_eq!(fs::read_to_string(victim.join("main.luau"))?, "mine");
        assert_eq!(fs::read_dir(&victim)?.count(), 1);
        Ok(())
    }
}
