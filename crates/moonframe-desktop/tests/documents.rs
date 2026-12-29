//! Document lifecycle over real files, with a store that can be held open in
//! the middle of a save.
#![allow(clippy::unwrap_used)]

mod private_dir;

use {
    moonframe_desktop::{
        ConflictChoice, Document, DocumentState, DocumentStore, Documents, Draft, DraftStore,
        Error, FileDocuments, FileDrafts, HostId, Kind, MAX_DOCUMENT_BYTES, ObjectId, ObjectRef,
        ProviderId, Revision, Stored,
    },
    private_dir::private_dir,
    std::{
        fs,
        io::Write,
        path::{Path, PathBuf},
        sync::{Arc, Barrier, Mutex},
        thread,
    },
};

struct Desk {
    dir: tempfile::TempDir,
    files: Arc<FileDocuments>,
    drafts: Option<Arc<FileDrafts>>,
    documents: Documents,
}

fn documents(store: Arc<dyn DocumentStore>, drafts: Option<Arc<dyn DraftStore>>) -> Documents {
    Documents::new(
        HostId::new("notes").unwrap(),
        ProviderId::new("files").unwrap(),
        Kind::text(),
        store,
        drafts,
    )
}

impl Desk {
    fn new() -> Self {
        Self::at(private_dir())
    }

    fn at(dir: tempfile::TempDir) -> Self {
        let files = Arc::new(FileDocuments::new());
        for name in ["note", "copy"] {
            files.bind(id(name), dir.path().join(format!("{name}.md")));
        }
        let drafts = Arc::new(FileDrafts::open(dir.path().join("drafts")).unwrap());
        Self {
            documents: documents(files.clone(), Some(drafts.clone())),
            drafts: Some(drafts),
            files,
            dir,
        }
    }

    /// As after a crash: nothing closed, only files left.
    fn restart(self) -> Self {
        let Self {
            dir,
            files,
            drafts,
            documents,
        } = self;
        drop((documents, drafts, files));
        Self::at(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(format!("{name}.md"))
    }

    fn write(&self, name: &str, text: &str) {
        // A new file each time, as most editors save.
        let temp = self.dir.path().join("external");
        fs::write(&temp, text).unwrap();
        fs::rename(temp, self.path(name)).unwrap();
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    fn open(&self, text: &str) -> Document {
        self.write("note", text);
        self.documents.open(&reference("note")).unwrap()
    }
}

fn id(name: &str) -> ObjectId {
    ObjectId::new(name).unwrap()
}

fn reference(name: &str) -> ObjectRef {
    ObjectRef {
        origin: HostId::new("notes").unwrap(),
        provider: ProviderId::new("files").unwrap(),
        kind: Kind::text(),
        id: id(name),
        revision: Revision::new("1").unwrap(),
    }
}

fn typed(document: &Document, text: &str) -> u64 {
    let (edit, _) = document.content();
    document.edit(edit, text.into()).unwrap()
}

fn text(document: &Document) -> String {
    String::from_utf8(document.content().1.to_vec()).unwrap()
}

fn save(document: &Document) -> Result<DocumentState, Error> {
    let base = document.snapshot().saved;
    document.save(base.as_ref()).map(|now| now.state)
}

#[test]
fn edits_and_saves_move_separate_revisions() {
    let desk = Desk::new();
    let note = desk.open("one");
    let opened = note.snapshot();
    assert_eq!((opened.state, opened.edit), (DocumentState::Clean, 1));
    assert_eq!(typed(&note, "two"), 2);
    assert_eq!(note.snapshot().state, DocumentState::Dirty);
    assert_eq!(desk.text("note"), "one", "typing never writes the file");
    // A late writer, such as an undo made before that typing, is refused.
    assert_eq!(note.edit(1, b"late".to_vec()), Err(Error::Conflict));
    let saved = note.save(opened.saved.as_ref()).unwrap();
    assert_eq!((saved.state, saved.edit), (DocumentState::Clean, 2));
    assert_ne!(saved.saved, opened.saved);
    assert_eq!(desk.text("note"), "two");
    assert_eq!(note.save(opened.saved.as_ref()), Err(Error::Conflict));
    assert_eq!(
        note.edit(2, vec![0; MAX_DOCUMENT_BYTES + 1]),
        Err(Error::TooLarge)
    );
    let left: Vec<_> = fs::read_dir(desk.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 2, "only the note and drafts: {left:?}");
}

/// Stops inside `replace` until the test has looked around.
struct Held {
    files: Arc<FileDocuments>,
    entered: Barrier,
    release: Barrier,
}

impl DocumentStore for Held {
    fn read(&self, id: &ObjectId) -> Result<Option<Stored>, Error> {
        self.files.read(id)
    }

    fn replace(
        &self,
        id: &ObjectId,
        expected: Option<&Stored>,
        content: &[u8],
    ) -> Result<Revision, Error> {
        self.entered.wait();
        self.release.wait();
        self.files.replace(id, expected, content)
    }
}

#[test]
fn typing_during_a_save_stays_and_stays_dirty() {
    let desk = Desk::new();
    desk.write("note", "one");
    let held = Arc::new(Held {
        files: desk.files.clone(),
        entered: Barrier::new(2),
        release: Barrier::new(2),
    });
    let note = documents(held.clone(), None)
        .open(&reference("note"))
        .unwrap();
    typed(&note, "two");
    let saver = note.clone();
    let saving = thread::spawn(move || save(&saver));
    held.entered.wait();
    assert_eq!(note.snapshot().state, DocumentState::Saving);
    assert_eq!(save(&note), Err(Error::Busy));
    assert_eq!(note.close(true), Err(Error::Busy));
    typed(&note, "three");
    held.release.wait();
    assert_eq!(saving.join().unwrap(), Ok(DocumentState::Dirty));
    assert_eq!(
        (desk.text("note"), text(&note)),
        ("two".into(), "three".into())
    );
}

#[test]
fn external_change_keeps_the_draft_until_a_person_chooses() {
    let desk = Desk::new();
    let note = desk.open("one");
    typed(&note, "mine");
    desk.write("note", "theirs");
    assert_eq!(save(&note), Err(Error::Conflict));
    let conflict = note.snapshot();
    assert_eq!(conflict.state, DocumentState::Conflict);
    assert_eq!(
        (desk.text("note"), text(&note)),
        ("theirs".into(), "mine".into())
    );
    assert_eq!(save(&note), Err(Error::Conflict), "still no overwrite");

    // They saved again after the person looked.
    desk.write("note", "theirs, again");
    let seen = conflict.external.unwrap();
    assert_eq!(
        note.resolve(ConflictChoice::TakeTheirs { external: seen }),
        Err(Error::Conflict)
    );
    let external = note.snapshot().external;
    assert_eq!(
        note.resolve(ConflictChoice::KeepMine { external })
            .unwrap()
            .state,
        DocumentState::Dirty
    );
    assert_eq!(
        desk.text("note"),
        "theirs, again",
        "choosing writes nothing"
    );
    assert_eq!(save(&note), Ok(DocumentState::Clean));
    assert_eq!(desk.text("note"), "mine");

    typed(&note, "mine, edited");
    desk.write("note", "newest");
    let external = note.refresh().unwrap().external.unwrap();
    let taken = note
        .resolve(ConflictChoice::TakeTheirs { external })
        .unwrap();
    assert_eq!(
        (taken.state, text(&note)),
        (DocumentState::Clean, "newest".into())
    );
    desk.write("note", "followed");
    assert_eq!(note.refresh().unwrap().state, DocumentState::Clean);
    assert_eq!(text(&note), "followed", "an unedited document follows");
}

#[test]
fn save_as_never_replaces_and_settles_a_conflict() {
    let desk = Desk::new();
    let note = desk.open("one");
    typed(&note, "mine");
    desk.write("note", "theirs");
    desk.write("copy", "occupied");
    assert_eq!(save(&note), Err(Error::Conflict));
    assert_eq!(note.save_as(id("copy")), Err(Error::Conflict));
    assert_eq!(note.save_as(id("unbound")), Err(Error::Denied));
    assert_eq!(note.snapshot().state, DocumentState::Conflict);
    fs::remove_file(desk.path("copy")).unwrap();
    let moved = note.save_as(id("copy")).unwrap();
    assert_eq!(
        (moved.state, moved.document),
        (DocumentState::Clean, id("copy"))
    );
    assert_eq!(
        (desk.text("note"), desk.text("copy")),
        ("theirs".into(), "mine".into())
    );
    // The old ID is free again, without a draft.
    assert_eq!(
        text(&desk.documents.open(&reference("note")).unwrap()),
        "theirs"
    );

    let new = desk.documents.create().unwrap();
    assert_eq!(new.reference(), None);
    typed(&new, "first");
    assert_eq!(new.save_as(id("copy")).err(), Some(Error::Busy));
}

#[test]
fn a_crash_recovers_the_draft_and_notices_what_happened_since() {
    let desk = Desk::new();
    let note = desk.open("one");
    typed(&note, "draft");
    note.keep_draft().unwrap();
    assert_eq!(note.close(false), Err(Error::Conflict));
    drop(note);

    let desk = desk.restart();
    assert_eq!(
        desk.drafts.as_ref().unwrap().waiting(),
        Ok(vec![id("note")])
    );
    // Opening past the draft would lose it.
    assert_eq!(
        desk.documents.open(&reference("note")).err(),
        Some(Error::Conflict)
    );
    let note = desk.documents.recover(&id("note")).unwrap().unwrap();
    assert_eq!(
        (note.snapshot().state, text(&note)),
        (DocumentState::Dirty, "draft".into())
    );
    assert_eq!(desk.text("note"), "one", "recovery saves nothing");
    drop(note);

    desk.write("note", "external");
    let desk = desk.restart();
    let note = desk.documents.recover(&id("note")).unwrap().unwrap();
    assert_eq!(
        (note.snapshot().state, text(&note)),
        (DocumentState::Conflict, "draft".into())
    );
    drop(note);

    // The save landed and the app died before its draft was removed.
    desk.write("note", "draft");
    let note = desk.documents.recover(&id("note")).unwrap().unwrap();
    assert_eq!(note.snapshot().state, DocumentState::Clean);
    note.keep_draft().unwrap();
    assert!(desk.drafts.as_ref().unwrap().waiting().unwrap().is_empty());
}

#[test]
fn a_missing_file_is_not_recreated_unasked() {
    let desk = Desk::new();
    let note = desk.open("one");
    fs::remove_file(desk.path("note")).unwrap();
    let gone = note.refresh().unwrap();
    assert_eq!((gone.state, gone.external), (DocumentState::Conflict, None));
    assert_eq!(save(&note), Err(Error::Conflict));
    assert!(!desk.path("note").exists());
    note.resolve(ConflictChoice::KeepMine { external: None })
        .unwrap();
    assert_eq!(save(&note), Ok(DocumentState::Clean));
    assert_eq!(desk.text("note"), "one");
    note.close(false).unwrap();
    assert_eq!(note.edit(1, vec![]), Err(Error::Stale));
    fs::remove_file(desk.path("note")).unwrap();
    assert_eq!(
        desk.documents.open(&reference("note")).err(),
        Some(Error::Stale)
    );
}

#[test]
fn closing_frees_the_id_once_and_one_document_is_open_per_id() {
    let desk = Desk::new();
    let note = desk.open("one");
    assert_eq!(
        desk.documents.open(&reference("note")).err(),
        Some(Error::Busy)
    );
    note.close(false).unwrap();
    let again = desk.documents.open(&reference("note")).unwrap();
    drop(note);
    assert_eq!(
        desk.documents.open(&reference("note")).err(),
        Some(Error::Busy),
        "a closed clone does not free the next owner's claim"
    );
    drop(again);
    let mut foreign = reference("note");
    foreign.provider = ProviderId::new("mail").unwrap();
    assert_eq!(desk.documents.open(&foreign).err(), Some(Error::Denied));
    desk.files.unbind(&id("note"));
    assert_eq!(
        desk.documents.open(&reference("note")).err(),
        Some(Error::Denied)
    );
}

#[cfg(unix)]
#[test]
fn files_keep_their_mode_links_are_refused_and_drafts_are_private() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let mode = |path: PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let desk = Desk::new();
    let note = desk.open("one");
    fs::set_permissions(desk.path("note"), fs::Permissions::from_mode(0o640)).unwrap();
    typed(&note, "two");
    note.keep_draft().unwrap();
    assert_eq!(mode(desk.dir.path().join("drafts")), 0o700);
    assert_eq!(mode(desk.dir.path().join("drafts/note~0.draft")), 0o600);
    assert_eq!(save(&note), Ok(DocumentState::Clean));
    assert_eq!(mode(desk.path("note")), 0o640);
    symlink(desk.path("note"), desk.path("copy")).unwrap();
    assert_eq!(
        desk.documents.open(&reference("copy")).err(),
        Some(Error::Denied)
    );
    assert!(matches!(
        FileDrafts::open(desk.dir.path().join("drafts")),
        Err(Error::Busy)
    ));
}

/// Many windows saving from the same revision: one wins each round and no
/// accepted save is lost.
#[test]
fn concurrent_stale_saves_have_one_winner() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    fs::write(&path, "0").unwrap();
    // A store each, as in separate processes.
    let stores: Vec<_> = (0..4)
        .map(|_| {
            let files = FileDocuments::new();
            files.bind(id("note"), &path);
            files
        })
        .collect();
    let shared = cfg!(not(unix));
    for round in 1..=40 {
        let base = stores[0].read(&id("note")).unwrap().unwrap();
        let start = Barrier::new(4);
        let won = Mutex::new(Vec::new());
        thread::scope(|scope| {
            for window in 0..4 {
                let files = &stores[if shared {
                    0
                } else {
                    window
                }];
                let (base, start, won) = (&base, &start, &won);
                scope.spawn(move || {
                    let text = format!("{round}.{window}");
                    start.wait();
                    match files.replace(&id("note"), Some(base), text.as_bytes()) {
                        Ok(_) => won.lock().unwrap().push(text),
                        Err(error) => assert_eq!(error, Error::Conflict),
                    }
                });
            }
        });
        let won = won.into_inner().unwrap();
        assert_eq!(won.len(), 1, "round {round}: {won:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), won[0]);
    }
}

/// Same file, same size, same modification time: only the bytes differ.
fn rewrite_unnoticed(path: &Path, text: &str) {
    let before = fs::metadata(path).unwrap();
    assert_eq!(before.len(), text.len() as u64);
    let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
    file.set_modified(before.modified().unwrap()).unwrap();
}

#[test]
fn a_rewrite_that_keeps_size_and_time_is_still_a_conflict() {
    let desk = Desk::new();
    let note = desk.open("aaaa");
    let opened = note.snapshot().saved;
    typed(&note, "mine");
    rewrite_unnoticed(&desk.path("note"), "bbbb");
    assert_eq!(save(&note), Err(Error::Conflict));
    let conflict = note.snapshot();
    assert_eq!(conflict.state, DocumentState::Conflict);
    assert_eq!(conflict.external, opened, "the revision alone did not tell");
    assert_eq!(desk.text("note"), "bbbb");

    // And again, after the person looked at that one.
    rewrite_unnoticed(&desk.path("note"), "cccc");
    let external = conflict.external.unwrap();
    let take = ConflictChoice::TakeTheirs { external };
    assert_eq!(note.resolve(take.clone()), Err(Error::Conflict));
    assert_eq!(text(&note), "mine");
    note.resolve(take).unwrap();
    assert_eq!(text(&note), "cccc");

    // Unedited text follows, and a choice to keep the draft is honored.
    rewrite_unnoticed(&desk.path("note"), "dddd");
    assert_eq!(note.refresh().unwrap().state, DocumentState::Clean);
    assert_eq!(text(&note), "dddd");
    typed(&note, "kept");
    rewrite_unnoticed(&desk.path("note"), "eeee");
    let external = note.refresh().unwrap().external;
    note.resolve(ConflictChoice::KeepMine { external }).unwrap();
    assert_eq!(save(&note), Ok(DocumentState::Clean));
    assert_eq!(desk.text("note"), "kept");
}

#[test]
fn a_draft_notices_such_a_rewrite_after_a_restart() {
    let desk = Desk::new();
    let note = desk.open("aaaa");
    typed(&note, "mine");
    note.keep_draft().unwrap();
    drop(note);
    let desk = desk.restart();
    rewrite_unnoticed(&desk.path("note"), "bbbb");
    let note = desk.documents.recover(&id("note")).unwrap().unwrap();
    assert_eq!(note.snapshot().state, DocumentState::Conflict);
    assert_eq!(
        (text(&note), desk.text("note")),
        ("mine".into(), "bbbb".into())
    );
}

#[test]
fn the_same_text_written_again_is_no_conflict() {
    let desk = Desk::new();
    let note = desk.open("one");
    typed(&note, "two");
    desk.write("note", "one");
    assert_eq!(save(&note), Ok(DocumentState::Clean));
    assert_eq!(desk.text("note"), "two");
}

/// Refuses drafts of one document, as a full disk might.
struct Picky(Arc<FileDrafts>, ObjectId);

impl DraftStore for Picky {
    fn load(&self, id: &ObjectId) -> Result<Option<Draft>, Error> {
        self.0.load(id)
    }

    fn keep(&self, id: &ObjectId, draft: &Draft) -> Result<(), Error> {
        if *id == self.1 {
            return Err(Error::Unavailable);
        }
        self.0.keep(id, draft)
    }

    fn remove(&self, id: &ObjectId) -> Result<(), Error> {
        self.0.remove(id)
    }
}

#[test]
fn typing_during_save_as_always_has_a_draft() {
    for refused in ["nothing", "copy"] {
        let desk = Desk::new();
        desk.write("note", "one");
        let drafts = desk.drafts.clone().unwrap();
        let held = Arc::new(Held {
            files: desk.files.clone(),
            entered: Barrier::new(2),
            release: Barrier::new(2),
        });
        let note = documents(
            held.clone(),
            Some(Arc::new(Picky(drafts.clone(), id(refused)))),
        )
        .open(&reference("note"))
        .unwrap();
        typed(&note, "two");
        note.keep_draft().unwrap();
        let saver = note.clone();
        let saving = thread::spawn(move || saver.save_as(id("copy")));
        held.entered.wait();
        typed(&note, "three");
        held.release.wait();
        let saved = saving.join().unwrap().unwrap();
        assert_eq!(
            (saved.state, saved.document),
            (DocumentState::Dirty, id("copy"))
        );
        assert_eq!(
            (desk.text("copy"), text(&note)),
            ("two".into(), "three".into())
        );
        if refused == "copy" {
            // The new draft failed, so the old one is still there.
            assert_eq!(drafts.waiting(), Ok(vec![id("note")]));
            assert_eq!(drafts.load(&id("note")).unwrap().unwrap().content, b"two");
        } else {
            assert_eq!(drafts.waiting(), Ok(vec![id("copy")]));
            assert_eq!(drafts.load(&id("copy")).unwrap().unwrap().content, b"three");
        }
    }
}

/// An editor that takes no lock saves while we do. Ours never began from its
/// text, so whatever the order, its save is what stays.
#[test]
fn an_editor_saving_at_the_same_moment_always_wins() {
    let desk = Desk::new();
    for round in 0..60 {
        desk.write("note", "base");
        let base = desk.files.read(&id("note")).unwrap().unwrap();
        let start = Barrier::new(2);
        let theirs = format!("theirs {round}");
        thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                // Land at different points of our save.
                thread::sleep(std::time::Duration::from_micros(round * 100));
                desk.write("note", &theirs);
            });
            start.wait();
            let _ = desk.files.replace(&id("note"), Some(&base), b"ours");
        });
        assert_eq!(desk.text("note"), theirs);
    }
}
