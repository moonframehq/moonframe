//! Run with cargo test --release -p moonframe-desktop --test session_bench -- --ignored --nocapture.
//! Worker time, file syncs included. None of it runs on a frame.
#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::{
        Availability, Checkpoint, ComponentId, DocumentEntry, Documents, EntryId, Error,
        FileDocuments, HostId, Kind, MAX_SESSION_ENTRIES, ObjectId, ObjectRef, Placement,
        ProviderEntry, ProviderId, RestoreHost, RestoredSession, SessionFile, SessionPolicy,
        ViewEntry, ViewSchema,
    },
    std::{
        collections::BTreeMap,
        fs,
        hint::black_box,
        sync::Arc,
        time::{Duration, Instant},
    },
};

struct Nothing;

impl RestoreHost for Nothing {
    fn provider(&mut self, _: &ProviderEntry) -> Result<(), Error> {
        Ok(())
    }

    fn document(&mut self, entry: &DocumentEntry, _: bool) -> Result<ObjectRef, Error> {
        Ok(entry.object.clone())
    }

    fn view(
        &mut self,
        _: &ViewEntry,
        _: Option<(Availability, Option<&ObjectRef>)>,
    ) -> Result<(), Error> {
        Ok(())
    }

    fn place(&mut self, _: &Placement) -> Result<(), Error> {
        Ok(())
    }
}

fn measure(name: &str, count: usize, mut run: impl FnMut()) {
    let mut times: Vec<Duration> = (0..count)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed()
        })
        .collect();
    times.sort_unstable();
    let at = |percent: usize| times[(count - 1) * percent / 100];
    println!("{name}: p50 {:?} p95 {:?} p99 {:?}", at(50), at(95), at(99));
}

#[test]
#[ignore = "release timing of the largest session and of document edits and saves"]
fn sessions_and_documents() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = (
        HostId::new("host").unwrap(),
        ProviderId::new("notes").unwrap(),
    );
    let mut policy = SessionPolicy::new();
    policy.allow_provider(host.clone(), owner.clone());
    policy
        .allow_view(ViewSchema::new("note", 1).unwrap().anchors())
        .unwrap();
    let mut session = Checkpoint::new();
    for index in 0..MAX_SESSION_ENTRIES {
        let id = EntryId::new(format!("e{index}")).unwrap();
        let mut object = ObjectRef::wav("host", "notes", "1").unwrap();
        object.kind = Kind::text();
        session.add_document(id.clone(), object);
        session.views.push(ViewEntry {
            id: id.clone(),
            component: ComponentId::new("note").unwrap(),
            version: 1,
            document: Some(id),
            anchors: (0..8).map(|_| ObjectId::random()).collect(),
            selected: None,
            position: None,
            state: BTreeMap::new(),
        });
    }
    let file = SessionFile::new(dir.path().join("session.json"), policy.clone());
    file.save(0, session.clone()).unwrap();
    measure("load 256 documents and views", 200, || {
        black_box(file.load().unwrap());
    });
    measure("restore 256 documents and views", 200, || {
        black_box(RestoredSession::restore(
            session.clone(),
            &policy,
            &mut Nothing,
        ));
    });
    let mut revision = 1;
    measure("save 256 documents and views", 50, || {
        revision = file.save(revision, session.clone()).unwrap();
    });

    let path = dir.path().join("note.md");
    fs::write(&path, vec![b'a'; 1024 * 1024]).unwrap();
    let mut object = ObjectRef::wav("host", "notes", "1").unwrap();
    object.kind = Kind::text();
    let files = Arc::new(FileDocuments::new());
    files.bind(object.id.clone(), path);
    let documents = Documents::new(host, owner, Kind::text(), files, None);
    let note = documents.open(&object).unwrap();
    let text = vec![b'b'; 1024 * 1024];
    measure("edit 1 MiB", 200, || {
        note.edit(note.snapshot().edit, text.clone()).unwrap();
    });
    measure("save 1 MiB", 50, || {
        let now = note.snapshot();
        note.edit(now.edit, text.clone()).unwrap();
        note.save(now.saved.as_ref()).unwrap();
    });
}
