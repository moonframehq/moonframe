//! Exercise the real M11 adapter against the M13 worker's files and locks.
#[path = "../../tasks/store.rs"]
mod legacy;

use {
    super::{Checkpoint, Rows, Storage, disk},
    std::{
        fs::{self, DirBuilder, OpenOptions, Permissions},
        io::{self, Write},
        os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink},
        path::{Path, PathBuf},
        thread,
        time::{SystemTime, UNIX_EPOCH},
    },
};

const TALLY_DIR: &str = ".meridian-tally";
const TALLY_FILE: &str = ".meridian-tally.json";
const ZERO: Checkpoint = Checkpoint::Tally { count: 0, step: 1 };
const ZERO_BYTES: &[u8] = br#"{"count":0,"step":1}"#;

struct Home(PathBuf);

impl Home {
    fn new() -> io::Result<Self> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let thread = thread::current().id();
        let path = std::env::temp_dir()
            .canonicalize()?
            .join(format!("m13-{}-{thread:?}-{stamp}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    fn tally(&self) -> PathBuf {
        self.0.join(TALLY_DIR).join(TALLY_FILE)
    }

    fn open(&self, id: &str) -> io::Result<Storage> {
        Storage::open(&self.0, id)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn seed(path: &Path, bytes: &[u8]) -> io::Result<()> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?
        .write_all(bytes)
}

#[test]
fn legacy_and_shared_tasks_exchange_exact_bytes_and_lock() -> io::Result<()> {
    let home = Home::new()?;
    let path = home.0.join(".meridian-tasks.json");
    assert_eq!(home.0.join(legacy::NAME), path);
    let rows = vec![
        ("two \"quotes\"".to_owned(), false),
        ("été".to_owned(), true),
    ];
    let bytes = r#"[["two \"quotes\"",false],["été",true]]"#.as_bytes();
    let mut old = legacy::Store::open(&home.0)?;
    assert!(home.open("tasks").is_err());
    let mut tally = home.open("tally")?;
    old.save(&rows)?;
    assert_eq!(fs::read(&path)?, bytes);
    drop(old);

    let mut tasks = home.open("tasks")?;
    assert!(legacy::Store::open(&home.0).is_err());
    assert_eq!(tasks.load(), Some(Checkpoint::Tasks(rows.clone())));
    tally.save(&ZERO)?;
    tasks.save(&Checkpoint::Tasks(Vec::new()))?;
    assert_eq!(fs::read(&path)?, b"[]");
    drop(tasks);
    let mut tasks = home.open("tasks")?;
    assert_eq!(tasks.load(), Some(Checkpoint::Tasks(Vec::new())));
    tasks.save(&Checkpoint::Tasks(rows.clone()))?;
    drop(tasks);
    assert_eq!(fs::read(path)?, bytes);
    assert_eq!(legacy::Store::open(&home.0)?.rows(), rows);
    Ok(())
}

#[test]
fn independent_writers_and_private_files() -> io::Result<()> {
    let home = Home::new()?;
    let mut tally = home.open("tally")?;
    let mut tasks = home.open("tasks")?;
    assert!(home.open("tally").is_err());
    assert!(home.open("tasks").is_err());
    assert_eq!(tasks.load(), None);
    assert_eq!(tally.load(), None);
    assert_eq!(home.0.join(TALLY_DIR).metadata()?.mode() & 0o7777, 0o700);
    let full = Checkpoint::Tasks(vec![("é".repeat(60), false); 24]);
    let high = Checkpoint::Tally {
        count: 999_999,
        step: 10,
    };
    thread::scope(|scope| -> io::Result<()> {
        let writer = scope.spawn(|| {
            tasks.save(&Checkpoint::Tasks(Vec::new()))?;
            tasks.save(&full)
        });
        tally.save(&ZERO)?;
        assert_eq!(fs::read(home.tally())?, ZERO_BYTES);
        tally.save(&Checkpoint::Tally { count: 3, step: 5 })?;
        tally.save(&high)?;
        writer
            .join()
            .map_err(|_| io::Error::other("Tasks writer"))?
    })?;
    drop((tasks, tally));
    assert_eq!(home.open("tasks")?.load(), Some(full));
    assert_eq!(home.open("tally")?.load(), Some(high));
    for path in [home.tally(), home.0.join(legacy::NAME)] {
        let meta = path.metadata()?;
        assert_eq!(meta.mode() & 0o7777, 0o600);
        assert_eq!(meta.nlink(), 1);
    }
    Ok(())
}

#[test]
fn reject_unknown_apps_wrong_types_and_invalid_saves() -> io::Result<()> {
    let home = Home::new()?;
    for id in ["", "convert", "Tasks", "../tally", "tasks/other"] {
        assert!(home.open(id).is_err());
    }
    assert!(fs::read_dir(&home.0)?.next().is_none());
    let mut tasks = home.open("tasks")?;
    let mut tally = home.open("tally")?;
    assert!(tasks.save(&ZERO).is_err());
    assert!(tally.save(&Checkpoint::Tasks(Vec::new())).is_err());
    assert!(!home.tally().try_exists()?);
    tally.save(&ZERO)?;
    let before = home.tally().metadata()?.ino();
    for (count, step) in [(-1, 1), (1_000_000, 5), (0, 0), (1, 2), (2, -10)] {
        assert!(tally.save(&Checkpoint::Tally { count, step }).is_err());
    }
    assert_eq!(tally.load(), Some(ZERO));
    assert_eq!(home.tally().metadata()?.ino(), before);
    assert_eq!(fs::read(home.tally())?, ZERO_BYTES);
    for text in [
        "",
        " \t",
        "  ",
        "a\nb",
        "\0",
        "a\u{2028}",
        "\u{2029}b",
        &"é".repeat(61),
    ] {
        let invalid = Checkpoint::Tasks(vec![(text.to_owned(), false)]);
        assert!(tasks.save(&invalid).is_err());
    }
    let too_many = Checkpoint::Tasks(vec![("ok".to_owned(), true); 25]);
    assert!(tasks.save(&too_many).is_err());
    assert_eq!(tasks.load(), None);
    assert!(!home.0.join(legacy::NAME).try_exists()?);
    Ok(())
}

#[test]
fn damaged_and_noncanonical_files_are_preserved() -> io::Result<()> {
    let home = Home::new()?;
    drop(home.open("tally")?);
    let path = home.tally();
    seed(&path, b"")?;
    for bytes in [
        "",
        "{",
        "[]",
        r#"{"count":-1,"step":1}"#,
        r#"{"count":1000000,"step":1}"#,
        r#"{"count":0,"step":2}"#,
        r#"{"count":0.0,"step":1}"#,
        r#"{"count":"0","step":1}"#,
        r#"{"count":0,"step":true}"#,
        r#"{"count":0}"#,
        r#"{"count":0,"step":1,"history":[]}"#,
        r#"{"count":0,"count":0,"step":1}"#,
        r#"{"step":1,"count":0}"#,
        r#"{"count":0, "step":1}"#,
        &" ".repeat(8193),
    ] {
        fs::write(&path, bytes)?;
        assert!(home.open("tally").is_err());
        assert_eq!(fs::read(&path)?, bytes.as_bytes());
    }
    let tasks = home.0.join(legacy::NAME);
    seed(&tasks, b"[]")?;
    for bytes in [r#"[[" ",true]]"#, r#"[["a",1]]"#, "[ ]", "[]\n"] {
        fs::write(&tasks, bytes)?;
        assert!(home.open("tasks").is_err());
        assert_eq!(fs::read(&tasks)?, bytes.as_bytes());
    }
    Ok(())
}

#[test]
fn reject_redirects_links_and_public_permissions() -> io::Result<()> {
    let home = Home::new()?;
    let other = Home::new()?;
    let dir = home.0.join(TALLY_DIR);
    let path = home.tally();
    let outside = other.0.join(TALLY_FILE);
    seed(&outside, ZERO_BYTES)?;
    symlink(&other.0, &dir)?;
    assert!(home.open("tally").is_err());
    assert!(Storage::open(&dir, "tally").is_err());
    fs::remove_file(&dir)?;
    DirBuilder::new().mode(0o700).create(&dir)?;
    fs::set_permissions(&dir, Permissions::from_mode(0o755))?;
    assert!(home.open("tally").is_err());
    fs::set_permissions(&dir, Permissions::from_mode(0o700))?;
    symlink(&outside, &path)?;
    assert!(home.open("tally").is_err());
    fs::remove_file(&path)?;
    fs::hard_link(&outside, &path)?;
    assert!(home.open("tally").is_err());
    fs::remove_file(&path)?;
    assert_eq!(fs::read(outside)?, ZERO_BYTES);
    seed(&path, ZERO_BYTES)?;
    fs::set_permissions(&path, Permissions::from_mode(0o644))?;
    assert!(home.open("tally").is_err());
    fs::set_permissions(&path, Permissions::from_mode(0o600))?;
    fs::set_permissions(&home.0, Permissions::from_mode(0o755))?;
    assert!(home.open("tally").is_err());
    Ok(())
}

#[test]
fn refuse_external_creation_changes_and_same_bytes_replacement() -> io::Result<()> {
    let home = Home::new()?;
    let path = home.tally();
    let mut tally = home.open("tally")?;
    let next = Checkpoint::Tally { count: 1, step: 1 };
    seed(&path, ZERO_BYTES)?;
    assert!(tally.save(&next).is_err());
    assert_eq!(tally.load(), None);
    assert_eq!(fs::read(&path)?, ZERO_BYTES);
    drop(tally);
    let mut tally = home.open("tally")?;
    fs::write(&path, br#"{"count":3,"step":5}"#)?;
    assert!(tally.save(&next).is_err());
    assert_eq!(tally.load(), Some(ZERO));
    assert_eq!(fs::read(&path)?, br#"{"count":3,"step":5}"#);
    let replacement = home.0.join("replacement");
    seed(&replacement, ZERO_BYTES)?;
    fs::rename(replacement, &path)?;
    assert!(tally.save(&next).is_err());
    assert_eq!(fs::read(&path)?, ZERO_BYTES);
    fs::remove_file(&path)?;
    assert!(tally.save(&next).is_err());
    assert!(!path.try_exists()?);
    Ok(())
}

#[test]
fn revalidate_home_and_locked_directory_without_recreating_it() -> io::Result<()> {
    let home = Home::new()?;
    let mut tally = home.open("tally")?;
    fs::set_permissions(&home.0, Permissions::from_mode(0o755))?;
    assert!(tally.save(&ZERO).is_err());
    fs::set_permissions(&home.0, Permissions::from_mode(0o700))?;
    let dir = home.0.join(TALLY_DIR);
    let moved = home.0.join("moved");
    fs::rename(&dir, &moved)?;
    assert!(tally.save(&ZERO).is_err());
    assert!(!dir.try_exists()?);
    DirBuilder::new().mode(0o700).create(&dir)?;
    assert!(tally.save(&ZERO).is_err());
    assert!(!home.tally().try_exists()?);
    assert!(!moved.join(TALLY_FILE).try_exists()?);
    Ok(())
}
