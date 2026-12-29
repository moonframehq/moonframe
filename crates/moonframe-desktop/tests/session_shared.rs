//! Two windows of two processes on one session file, at the provider's door.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod private_dir;

use {
    moonframe_core::Data,
    moonframe_desktop::{
        Documents, DraftStore, EntryId, FieldKind, FileDocuments, FileDrafts, HostId, Kind,
        ObjectId, ObjectRef, Placement, ProviderId, Revision, SessionFile, SessionPolicy,
        ViewSchema,
    },
    moonframe_providers::{
        Event, Handle, Native,
        desktop::session::{DesktopSessionHost, SessionProvider},
        from_json,
    },
    private_dir::private_dir,
    serde_json::{Value, json},
    std::{
        fs,
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc::{self, Receiver},
        },
    },
};

fn object(id: &str) -> ObjectRef {
    ObjectRef {
        origin: HostId::new("demo").unwrap(),
        provider: ProviderId::new("notes").unwrap(),
        kind: Kind::text(),
        id: ObjectId::new(id).unwrap(),
        revision: Revision::new("1").unwrap(),
    }
}

struct Window {
    provider: SessionProvider,
    handle: Handle,
    events: Receiver<Event>,
    placed: Arc<AtomicUsize>,
}

/// A window that starts with entry `note` on file `one`, and saves copies as
/// file `two`. Drafts are its own, or it has nowhere to keep any.
fn window(dir: &Path, drafts: Option<&str>) -> Window {
    let files = Arc::new(FileDocuments::new());
    for name in ["one", "two"] {
        files.bind(ObjectId::new(name).unwrap(), dir.join(name));
    }
    let drafts = drafts
        .map(|name| -> Arc<dyn DraftStore> { Arc::new(FileDrafts::open(dir.join(name)).unwrap()) });
    let (origin, notes) = (object("one").origin, object("one").provider);
    let documents = Documents::new(origin.clone(), notes.clone(), Kind::text(), files, drafts);
    let mut policy = SessionPolicy::new();
    policy.allow_provider(origin.clone(), notes.clone());
    policy
        .allow_view(
            ViewSchema::new("pane", 1)
                .unwrap()
                .field("at", FieldKind::Number),
        )
        .unwrap();
    let placed = Arc::new(AtomicUsize::new(0));
    let count = placed.clone();
    let mut provider = DesktopSessionHost::new(SessionFile::new(dir.join("session.json"), policy))
        .with_object(EntryId::new("note").unwrap(), object("one"))
        .with_documents(origin, notes, documents)
        .with_save_target(Arc::new(|_| ObjectId::new("two").ok()))
        .with_place(Arc::new(move |_: &Placement| {
            count.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }))
        .provider("shell");
    let (sender, events) = mpsc::channel();
    let handle = Handle::new(
        "desktop_session",
        dir,
        from_json(&json!({})).unwrap(),
        Arc::new(move |event| {
            let _ = sender.send(event);
        }),
    );
    provider.start(&handle).unwrap();
    Window {
        provider,
        handle,
        events,
        placed,
    }
}

impl Window {
    fn ask(&mut self, message: Value) -> Data {
        self.provider
            .receive(&self.handle, "shell", from_json(&message).unwrap());
        self.events
            .try_iter()
            .find_map(|event| match event {
                Event::Sent { msg, .. } => msg.get("desktop_session").cloned(),
                _ => None,
            })
            .unwrap()
    }

    fn restore(&mut self) -> Data {
        self.ask(json!({ "action": "restore" }))
    }

    /// Checkpoint view `id` at `at`, on `document` if there is one.
    fn keep(&mut self, id: &str, at: u32, document: Option<&str>) -> String {
        let view = json!({ "component": "pane", "document": document, "state": { "at": at } });
        let reply = self.ask(json!({ "action": "checkpoint", "views": { id: view } }));
        match reply.get("ok") {
            Some(Data::Bool(true)) => "ok".into(),
            _ => word(&reply, "code"),
        }
    }

    fn note(&mut self, action: &str) -> Data {
        self.ask(json!({ "action": action, "document": "note" }))
    }

    fn type_text(&mut self, text: &str) {
        let edit = word(&self.note("open"), "edit");
        let reply =
            self.ask(json!({ "action": "edit", "document": "note", "edit": edit, "text": text }));
        assert_eq!(reply.get("ok"), Some(&Data::Bool(true)), "{reply:?}");
    }
}

fn at<'a>(data: &'a Data, path: &str) -> &'a Data {
    path.split('.')
        .try_fold(data, |data, key| data.get(key))
        .unwrap_or(&Data::Nil)
}

fn word(data: &Data, path: &str) -> String {
    at(data, path).as_str().unwrap_or("-").into()
}

fn desk() -> tempfile::TempDir {
    let dir = private_dir();
    fs::write(dir.path().join("one"), "first").unwrap();
    dir
}

#[test]
fn saving_one_view_is_not_seeing_the_others() {
    let dir = desk();
    let (mut a, mut b) = (window(dir.path(), Some("a")), window(dir.path(), Some("b")));
    a.restore();
    assert_eq!(a.keep("left", 1, None), "ok");
    assert_eq!(a.keep("right", 1, None), "ok");
    b.restore();
    assert_eq!(b.keep("right", 2, None), "ok");

    // This save goes beside the other window's, and tells nobody about it.
    assert_eq!(a.keep("left", 3, None), "ok");
    assert_eq!(a.keep("right", 4, None), "conflict");
    assert_eq!(a.keep("right", 4, None), "conflict", "still");
    let shown = a.restore();
    assert_eq!(at(&shown, "views.right.state.at").as_f64(), Some(2.));
    assert_eq!(at(&shown, "views.left.state.at").as_f64(), Some(3.));
    assert_eq!(a.keep("right", 4, None), "ok");
}

#[test]
fn a_view_nobody_was_shown_is_not_written_over() {
    let dir = desk();
    let mut first = window(dir.path(), Some("a"));
    first.restore();
    assert_eq!(first.keep("left", 1, None), "ok");
    let mut late = window(dir.path(), Some("b"));
    assert_eq!(late.keep("left", 9, None), "conflict", "before restore");
}

#[test]
fn restoring_again_follows_another_windows_document_and_keeps_the_draft() {
    let dir = desk();
    let (mut a, mut b) = (window(dir.path(), Some("a")), window(dir.path(), Some("b")));
    a.restore();
    assert_eq!(a.keep("left", 1, Some("note")), "ok");
    a.type_text("typed here");

    b.restore();
    b.type_text("the copy");
    assert_eq!(word(&b.note("save_as"), "state"), "clean");

    // Until it restores, this window may not point the view back at `one`,
    // and its own save of the other file leaves the new reference alone.
    assert_eq!(a.keep("left", 2, Some("note")), "conflict");
    assert_eq!(a.keep("right", 2, None), "ok");
    let shown = b.restore();
    assert_eq!(word(&shown, "documents.note.status"), "ready");
    assert_eq!(word(&b.note("open"), "text"), "the copy");

    let shown = a.restore();
    assert_eq!(word(&shown, "documents.note.state"), "clean", "{shown:?}");
    assert_eq!(word(&shown, "views.left.status"), "ready");
    assert_eq!(word(&a.note("open"), "text"), "the copy");
    assert_eq!(a.keep("left", 2, Some("note")), "ok");
    assert_eq!(fs::read_to_string(dir.path().join("one")).unwrap(), "first");
    drop(a);

    // The text typed here waits for whoever opens `one` again.
    let drafts = FileDrafts::open(dir.path().join("a")).unwrap();
    let draft = drafts
        .load(&ObjectId::new("one").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(draft.content, b"typed here");
}

#[test]
fn without_a_place_for_drafts_the_edits_stay_open() {
    let dir = desk();
    let (mut a, mut b) = (window(dir.path(), None), window(dir.path(), Some("b")));
    a.restore();
    assert_eq!(a.keep("left", 1, Some("note")), "ok");
    a.type_text("typed here");
    b.restore();
    b.type_text("the copy");
    b.note("save_as");

    assert_eq!(word(&a.restore(), "code"), "conflict");
    assert_eq!(word(&a.note("open"), "text"), "typed here");
    assert_eq!(a.keep("left", 2, Some("note")), "conflict");
    a.note("save");
    assert_eq!(at(&a.restore(), "ok"), &Data::Bool(true));
    assert_eq!(word(&a.note("open"), "text"), "the copy");
}

#[test]
fn a_view_added_elsewhere_passes_this_windows_policy() {
    let dir = desk();
    let mut a = window(dir.path(), Some("a"));
    a.restore();
    assert_eq!(a.keep("left", 1, None), "ok");
    let path = dir.path().join("session.json");
    let mut file: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut newer = file["views"][0].clone();
    newer["id"] = json!("newer");
    newer["version"] = json!(2);
    file["views"].as_array_mut().unwrap().push(newer);
    file["placements"] = json!([{ "view": "left", "state": "windowed",
        "frame": { "x": 0.0, "y": 0.0, "width": 10.0, "height": 10.0 } }]);
    fs::write(&path, file.to_string()).unwrap();

    let shown = a.restore();
    assert_eq!(word(&shown, "views.newer.status"), "unsupported");
    assert_eq!(at(&shown, "views.newer.state"), &Data::Nil);
    assert_eq!(a.placed.load(Ordering::Relaxed), 0, "windows stay put");
    let next = window(dir.path(), Some("b"));
    assert_eq!(next.placed.load(Ordering::Relaxed), 1);
}

#[test]
fn restoring_again_changes_nothing_by_itself() {
    let dir = desk();
    let mut a = window(dir.path(), Some("a"));
    a.restore();
    assert_eq!(a.keep("left", 1, Some("note")), "ok");
    a.type_text("typed");
    let shown = a.restore();
    assert_eq!(word(&shown, "documents.note.state"), "dirty");
    assert_eq!(word(&a.note("open"), "text"), "typed");
    // A copy that no view shows yet is in no checkpoint, and stays open.
    let mut b = window(dir.path(), Some("b"));
    fs::remove_file(dir.path().join("session.json")).unwrap();
    b.restore();
    b.type_text("copied");
    b.note("save_as");
    b.restore();
    assert_eq!(word(&b.note("open"), "text"), "copied");
}
