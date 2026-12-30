use {super::*, std::os::unix::fs::symlink};

struct Browser {
    _temp: tempfile::TempDir,
    root: PathBuf,
    host: Handle,
    folders: Folders,
    told: Told,
}

impl Browser {
    fn open() -> Self {
        let temp = tempfile::Builder::new()
            .prefix("folders-")
            .tempdir()
            .unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("notes.txt"), "trip").unwrap();
        let (mut folders, host, told) = provider();
        folders.receive(&host, MOD, ask("look", &root));
        until(&told, "initial listing", |_, msg| {
            listed(msg, &root) == ["notes.txt"]
        });
        Self {
            _temp: temp,
            root,
            folders,
            host,
            told,
        }
    }

    fn request(&mut self, msg: Data) -> Data {
        self.told.lock().unwrap().clear();
        self.folders.receive(&self.host, MOD, msg);
        until(&self.told, "private change result", |to, msg| {
            to == MOD
                && ["review", "change_error", "changed"]
                    .iter()
                    .any(|k| msg.get(k).is_some())
        })
    }

    fn review(&mut self, action: &str, name: &str) -> Data {
        let revision = {
            let listing = self.folders.open[0].listed.lock().unwrap();
            listing
                .directories
                .get(&listing.path)
                .unwrap()
                .get("revision")
                .unwrap()
                .clone()
        };
        self.request(Data::map([
            ("prepare", action.into()),
            ("revision", revision),
            ("index", 1.into()),
            ("name", name.into()),
        ]))
    }

    fn confirm(&mut self, review: &Data) -> Data {
        self.request(Data::map([(
            "confirm",
            review.get("review").unwrap().clone(),
        )]))
    }
}

#[test]
fn rename_and_undo_require_distinct_reviews_and_never_clobber() {
    let mut b = Browser::open();
    let old = b.root.join("notes.txt");
    let new = b.root.join("plans.txt");
    let review = b.review("rename", "plans.txt");
    assert_eq!(review.get("from"), Some(&"notes.txt".into()));
    assert!(old.exists() && !new.exists());
    let changed = b.confirm(&review);
    assert_eq!(changed.get("undoable"), Some(&true.into()));
    until(&b.told, "renamed", |_, msg| {
        listed(msg, &b.root) == ["plans.txt"]
    });
    assert!(b.confirm(&review).get("change_error").is_some());
    let undo = b.review("undo", "untrusted");
    assert_eq!(undo.get("name"), Some(&"notes.txt".into()));
    fs::write(&old, "someone else").unwrap();
    assert!(b.confirm(&undo).get("change_error").is_some());
    assert_eq!(fs::read_to_string(&old).unwrap(), "someone else");
    assert_eq!(fs::read_to_string(&new).unwrap(), "trip");
}

#[test]
fn undo_restores_the_renamed_entry_and_rejects_a_replacement() {
    let mut b = Browser::open();
    for replace in [false, true] {
        let review = b.review("rename", "plans.txt");
        b.confirm(&review);
        until(&b.told, "renamed", |_, msg| {
            listed(msg, &b.root) == ["plans.txt"]
        });
        let undo = b.review("undo", "");
        if replace {
            let path = b.root.join("plans.txt");
            fs::remove_file(&path).unwrap();
            fs::write(&path, "new").unwrap();
            assert!(b.confirm(&undo).get("change_error").is_some());
            assert_eq!(fs::read_to_string(path).unwrap(), "new");
            return;
        }
        assert_eq!(b.confirm(&undo).get("undoable"), Some(&false.into()));
        until(&b.told, "restored", |_, msg| {
            listed(msg, &b.root) == ["notes.txt"]
        });
    }
}

#[test]
fn mkdir_uses_only_a_leaf_in_the_reviewed_folder() {
    let mut b = Browser::open();
    for bad in [
        "",
        "..",
        ".git",
        " x",
        "/tmp/test",
        "a/b",
        "a\\b",
        "../escape",
        "x\ny",
        "app.app",
        "x\u{202e}yy",
    ] {
        assert!(
            b.review("folder", bad).get("change_error").is_some(),
            "{bad}"
        );
    }
    let stale = Data::map([
        ("prepare", "folder".into()),
        ("name", "bad".into()),
        ("revision", (-1).into()),
    ]);
    assert!(b.request(stale).get("change_error").is_some());
    let review = b.review("folder", "Photos");
    let dir = b.root.join("Photos");
    assert!(!dir.exists());
    let confirm = Data::map([("confirm", review.get("review").unwrap().clone())]);
    b.folders.receive(&b.host, "window-1", confirm);
    assert!(!dir.exists());
    assert!(b.confirm(&review).get("changed").is_some());
    assert!(dir.is_dir());
}

#[test]
fn cancelled_and_redirected_reviews_cannot_write() {
    let mut b = Browser::open();
    let review = b.review("folder", "Photos");
    b.folders
        .receive(&b.host, MOD, Data::map([("cancel_change", true.into())]));
    assert!(b.confirm(&review).get("change_error").is_some());
    let review = b.review("rename", "changed");
    let file = b.root.join("notes.txt");
    fs::rename(&file, b.root.join("original")).unwrap();
    symlink("original", &file).unwrap();
    assert!(b.confirm(&review).get("change_error").is_some());
    assert!(file.is_symlink() && !b.root.join("changed").exists());
}

#[test]
fn navigating_outside_the_original_root_or_through_a_link_is_read_only() {
    let mut b = Browser::open();
    let outside = tempfile::Builder::new()
        .prefix("outside-")
        .tempdir()
        .unwrap();
    let path = outside.path().canonicalize().unwrap();
    fs::write(path.join("secret"), "").unwrap();
    let link = b.root.join("link");
    symlink(&path, &link).unwrap();
    for dest in [&path, &link] {
        b.folders.receive(&b.host, MOD, ask("open_dir", dest));
        until(&b.told, "read-only listing", |_, msg| {
            listed(msg, dest) == ["secret"]
        });
        assert!(b.review("folder", "escape").get("change_error").is_some());
    }
    assert!(!path.join("escape").exists());
}

#[test]
fn a_folder_swapped_after_review_and_mixed_messages_fail_closed() {
    let mut b = Browser::open();
    let review = b.review("folder", "Photos");
    let mixed = Data::map([
        ("confirm", review.get("review").unwrap().clone()),
        ("path", "/tmp".into()),
    ]);
    assert!(b.request(mixed).get("change_error").is_some());
    assert!(b.confirm(&review).get("change_error").is_some());
    let review = b.review("folder", "Photos");
    let temp = tempfile::tempdir().unwrap();
    let replaced = temp.path().join("moved");
    fs::rename(&b.root, &replaced).unwrap();
    fs::create_dir(&b.root).unwrap();
    let refused = b.confirm(&review);
    let created = b.root.join("Photos").exists() || replaced.join("Photos").exists();
    fs::remove_dir_all(&b.root).unwrap();
    fs::rename(&replaced, &b.root).unwrap();
    assert!(refused.get("change_error").is_some() && !created);
}

#[test]
fn another_listed_reader_has_no_review_channel() {
    let mut b = Browser::open();
    b.folders.readers = ["other", "folder-browser"].into_iter().collect();
    let reader = "other#files";
    b.folders.receive(&b.host, reader, ask("look", &b.root));
    let listing = until(&b.told, "read-only browser", |to, msg| {
        to == reader && listed(msg, &b.root) == ["notes.txt"]
    });
    assert_eq!(listing.get("editable"), Some(&false.into()));
    assert!(b.folders.open[0].changes.is_none());
    let review = b.review("folder", "Photos");
    b.folders.receive(
        &b.host,
        reader,
        Data::map([("confirm", review.get("review").unwrap().clone())]),
    );
    assert!(!b.root.join("Photos").exists());
}
