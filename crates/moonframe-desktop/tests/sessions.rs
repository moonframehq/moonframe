//! Checkpoint, migration and restore against a host that records every call.
#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::{
        Availability, Checkpoint, ComponentId, DocumentEntry, EntryId, Error, FieldKind, Frame,
        HostId, MAIN_WINDOW_ID, ObjectId, ObjectRef, Placement, ProviderEntry, ProviderId,
        RestoreHost, RestoredSession, Revision, SESSION_VERSION, SessionFile, SessionPolicy,
        ViewEntry, ViewSchema, ViewValue, WindowState, migrate,
    },
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        sync::{Arc, Barrier},
        thread,
    },
};

fn entry(id: &str) -> EntryId {
    EntryId::new(id).unwrap()
}

fn object(provider: &str, id: &str) -> ObjectRef {
    let mut object = ObjectRef::wav("host", provider, "1").unwrap();
    object.id = ObjectId::new(id).unwrap();
    object
}

fn view(id: &str, component: &str, document: Option<&str>) -> ViewEntry {
    ViewEntry {
        id: entry(id),
        component: ComponentId::new(component).unwrap(),
        version: 1,
        document: document.map(entry),
        anchors: Vec::new(),
        selected: None,
        position: None,
        state: BTreeMap::new(),
    }
}

fn policy() -> SessionPolicy {
    let mut policy = SessionPolicy::new();
    for provider in ["notes", "audio"] {
        policy.allow_provider(
            HostId::new("host").unwrap(),
            ProviderId::new(provider).unwrap(),
        );
    }
    for schema in [
        ViewSchema::new("note", 1)
            .unwrap()
            .field("wrap", FieldKind::Flag),
        ViewSchema::new("player", 1)
            .unwrap()
            .field("position", FieldKind::Number)
            .field(
                "size",
                FieldKind::Choice(vec!["small".into(), "large".into()]),
            ),
        ViewSchema::new("tabs", 1).unwrap().anchors(),
        ViewSchema::new("window", 1).unwrap(),
    ] {
        policy.allow_view(schema).unwrap();
    }
    policy
}

fn checkpoint() -> Checkpoint {
    let mut session = Checkpoint::new();
    session.add_document(entry("note"), object("notes", "n1"));
    session.add_document(entry("song"), object("audio", "a1"));
    let mut player = view("player", "player", Some("song"));
    player.state = BTreeMap::from([
        ("position".into(), ViewValue::Number(u64::MAX)),
        ("size".into(), ViewValue::Choice("small".into())),
    ]);
    session.views = vec![view("editor", "note", Some("note")), player];
    session.placements = vec![Placement {
        view: entry("player"),
        state: WindowState::Windowed,
        frame: Frame {
            x: -20.,
            y: 10.,
            width: 360.,
            height: 180.,
        },
        display: None,
        screen: None,
    }];
    session
}

#[derive(Default)]
struct Host {
    calls: Vec<String>,
    offline: BTreeSet<String>,
    denied: BTreeSet<String>,
    missing: BTreeSet<String>,
    moved: BTreeSet<String>,
    impostor: bool,
}

impl RestoreHost for Host {
    fn provider(&mut self, entry: &ProviderEntry) -> Result<(), Error> {
        self.calls.push(format!("provider {}", entry.provider));
        if self.offline.contains(entry.provider.as_str()) {
            return Err(Error::Unavailable);
        }
        Ok(())
    }

    fn document(&mut self, entry: &DocumentEntry, asked: bool) -> Result<ObjectRef, Error> {
        let id = entry.id.as_str();
        self.calls.push(format!("document {id} {asked}"));
        if self.missing.contains(id) {
            return Err(Error::Stale);
        }
        if self.denied.contains(id) && !asked {
            return Err(Error::Denied);
        }
        let mut object = entry.object.clone();
        if self.moved.contains(id) {
            object.revision = Revision::new("2").unwrap();
        }
        if self.impostor {
            object.id = ObjectId::new("other").unwrap();
        }
        Ok(object)
    }

    fn view(
        &mut self,
        entry: &ViewEntry,
        document: Option<(Availability, Option<&ObjectRef>)>,
    ) -> Result<(), Error> {
        let shown = document.map_or("alone", |(available, object)| {
            assert_eq!(object.is_some(), available.is_available());
            available.as_str()
        });
        self.calls.push(format!("view {} {shown}", entry.id));
        Ok(())
    }

    fn place(&mut self, placement: &Placement) -> Result<(), Error> {
        self.calls.push(format!("place {}", placement.view));
        Err(Error::Unavailable)
    }
}

fn names(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|&item| item.into()).collect()
}

#[test]
fn restores_in_order_and_isolates_every_failure() {
    let mut host = Host::default();
    let session = RestoredSession::restore(checkpoint(), &policy(), &mut host);
    assert_eq!(host.calls, [
        "provider notes",
        "provider audio",
        "document note false",
        "document song false",
        "view editor ready",
        "view player ready",
        "place player",
    ]);
    assert_eq!(session.view(&entry("editor")), Some(Availability::Ready));

    for (host, note, song) in [
        (
            Host {
                missing: names(&["note"]),
                offline: names(&["audio"]),
                ..Host::default()
            },
            Availability::Missing,
            Availability::Offline,
        ),
        (
            Host {
                moved: names(&["note"]),
                denied: names(&["song"]),
                ..Host::default()
            },
            Availability::Changed,
            Availability::Denied,
        ),
        (
            Host {
                impostor: true,
                ..Host::default()
            },
            Availability::Denied,
            Availability::Denied,
        ),
    ] {
        let mut host = host;
        let session = RestoredSession::restore(checkpoint(), &policy(), &mut host);
        assert_eq!(session.view(&entry("editor")), Some(note));
        assert_eq!(session.view(&entry("player")), Some(song));
        assert!(host.calls.contains(&"place player".into()), "layout stays");
    }
}

#[test]
fn an_offline_owner_is_never_asked_for_its_documents() {
    let mut host = Host {
        offline: names(&["audio"]),
        ..Host::default()
    };
    let mut session = RestoredSession::restore(checkpoint(), &policy(), &mut host);
    assert!(
        !host
            .calls
            .iter()
            .any(|call| call.starts_with("document song"))
    );
    // It came back, and the person chose the placeholder.
    host.offline.clear();
    host.calls.clear();
    assert_eq!(
        session.authorize(&entry("song"), &mut host),
        Ok(Availability::Ready)
    );
    assert_eq!(host.calls, [
        "provider audio",
        "document song true",
        "view player ready",
    ]);
}

#[test]
fn denied_objects_wait_for_the_person_one_at_a_time() {
    let mut host = Host {
        denied: names(&["note", "song"]),
        ..Host::default()
    };
    let mut session = RestoredSession::restore(checkpoint(), &policy(), &mut host);
    assert!(!host.calls.iter().any(|call| call.ends_with("true")));
    session.authorize(&entry("note"), &mut host).unwrap();
    assert_eq!(session.view(&entry("editor")), Some(Availability::Ready));
    assert_eq!(session.view(&entry("player")), Some(Availability::Denied));
    assert_eq!(
        session.authorize(&entry("nothing"), &mut host),
        Err(Error::Invalid)
    );
    // Still refused is an answer, not an error.
    host.missing = names(&["song"]);
    assert_eq!(
        session.authorize(&entry("song"), &mut host),
        Ok(Availability::Missing)
    );
}

#[test]
fn nothing_is_kept_or_restored_without_opting_in() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    let closed = SessionFile::new(&path, SessionPolicy::new());
    assert_eq!(closed.save(0, checkpoint()), Err(Error::Denied));
    assert!(!path.exists());
    assert_eq!(closed.save(0, Checkpoint::new()), Ok(1));

    let mut host = Host::default();
    let session = RestoredSession::restore(checkpoint(), &SessionPolicy::new(), &mut host);
    assert!(host.calls.is_empty(), "{:?}", host.calls);
    assert_eq!(
        session.view(&entry("player")),
        Some(Availability::Unsupported)
    );

    let open = SessionFile::new(&path, policy());
    for change in [
        |view: &mut ViewEntry| {
            view.state.insert("title".into(), ViewValue::Flag(true));
        },
        |view: &mut ViewEntry| {
            let secret = ViewValue::Choice("Dear diary".into());
            view.state.insert("size".into(), secret);
        },
        |view: &mut ViewEntry| view.version = 2,
        |view: &mut ViewEntry| view.anchors = vec![ObjectId::new("tab").unwrap()],
    ] {
        let mut session = checkpoint();
        change(&mut session.views[1]);
        assert_eq!(open.save(1, session), Err(Error::Denied));
    }
}

#[test]
fn the_format_has_no_room_for_authority_or_private_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    let file = SessionFile::new(&path, policy());
    assert_eq!(file.load(), Ok(None));
    assert_eq!(file.save(0, checkpoint()), Ok(1));
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(migrate(text.as_bytes()), file.load().map(Option::unwrap));
    for key in [
        "path",
        "label",
        "grant",
        "permit",
        "operation",
        "mount",
        "receipt",
        "content",
    ] {
        assert!(!text.contains(&format!("\"{key}\"")));
        let forged = text.replacen("\"version\"", &format!("\"{key}\": \"x\", \"version\""), 1);
        assert_eq!(migrate(forged.as_bytes()), Err(Error::Invalid), "{key}");
    }
    let forged = text.replacen("\"n1\"", "\"/Users/me/Diary.md\"", 1);
    assert_eq!(migrate(forged.as_bytes()), Err(Error::Invalid));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn dangling_and_duplicate_entries_are_invalid() {
    let dir = tempfile::tempdir().unwrap();
    let file = SessionFile::new(dir.path().join("s.json"), policy());
    for change in [
        |session: &mut Checkpoint| session.providers.truncate(1),
        |session: &mut Checkpoint| session.documents.truncate(1),
        |session: &mut Checkpoint| session.views.truncate(1),
        |session: &mut Checkpoint| session.views.push(session.views[0].clone()),
        |session: &mut Checkpoint| session.placements[0].frame.width = f32::NAN,
        |session: &mut Checkpoint| session.placements[0].frame.height = 0.,
    ] {
        let mut session = checkpoint();
        change(&mut session);
        assert_eq!(file.save(0, session), Err(Error::Invalid));
    }
    let mut session = checkpoint();
    let mut tabs = view("tabs", "tabs", None);
    tabs.anchors = (0..=256).map(|_| ObjectId::random()).collect();
    session.views.push(tabs);
    assert_eq!(file.save(0, session), Err(Error::TooLarge));
}

#[test]
fn a_window_place_from_before_sessions_migrates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    // Exactly what `moonframe::placement` writes to window.json.
    fs::write(
        &path,
        r#"{ "state": "maximized",
             "frame": { "x": 10.0, "y": 20.5, "width": 900.0, "height": 600.0 },
             "display": "37D8832A-2D66-02CA-B9F7-8F30A301B230",
             "screen": { "x": 0.0, "y": 0.0, "width": 1728.0, "height": 1117.0 } }"#,
    )
    .unwrap();
    let before = fs::read(&path).unwrap();
    let file = SessionFile::new(&path, policy());
    let session = file.load().unwrap().unwrap();
    assert_eq!(session.revision(), 0);
    assert_eq!(session.placements[0].view, entry(MAIN_WINDOW_ID));
    assert_eq!(session.placements[0].state, WindowState::Maximized);
    assert!(session.placements[0].display.is_some());
    assert_eq!(fs::read(&path).unwrap(), before, "reading migrates nothing");
    let mut host = Host::default();
    RestoredSession::restore(session.clone(), &policy(), &mut host);
    assert_eq!(host.calls, ["view main alone", "place main"]);
    assert_eq!(file.save(0, session), Ok(1));
    assert_eq!(file.load().unwrap().unwrap().placements.len(), 1);
}

#[test]
fn newer_and_damaged_files_are_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    let newer = format!(
        r#"{{ "format": "moonframe.session", "version": {}, "later": {{}} }}"#,
        SESSION_VERSION + 1
    );
    for (text, error) in [
        (newer.as_str(), Error::Unsupported),
        ("{ \"format\": \"moonframe.session\", \"ver", Error::Invalid),
        (
            r#"{ "format": "moonframe.document", "version": 1 }"#,
            Error::Invalid,
        ),
        (
            r#"{ "format": "moonframe.session", "version": 0 }"#,
            Error::Invalid,
        ),
    ] {
        fs::write(&path, text).unwrap();
        let file = SessionFile::new(&path, policy());
        assert_eq!(file.load(), Err(error));
        assert_eq!(file.save(0, checkpoint()), Err(error));
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
    let file = SessionFile::new(&path, policy());
    file.set_aside().unwrap();
    assert_eq!(file.save(0, checkpoint()), Ok(1));
}

/// Windows saving at once, each from what it read. None is lost: a refused
/// one reads again and adds to the winner's.
#[test]
fn concurrent_windows_never_lose_a_save() {
    const WINDOWS: usize = 8;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.json");
    let start = Arc::new(Barrier::new(WINDOWS));
    let threads: Vec<_> = (0..WINDOWS)
        .map(|window| {
            let (path, start) = (path.clone(), start.clone());
            thread::spawn(move || {
                // Each has its own file handle and lock, as a process does.
                let file = SessionFile::new(path, policy());
                start.wait();
                loop {
                    let mut session = file.load().unwrap().unwrap_or_default();
                    session
                        .views
                        .push(view(&format!("w{window}"), "note", None));
                    match file.save(session.revision(), session) {
                        Ok(revision) => return revision,
                        Err(error) => assert_eq!(error, Error::Conflict),
                    }
                }
            })
        })
        .collect();
    let mut revisions: Vec<u64> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    revisions.sort_unstable();
    assert_eq!(revisions, (1..=WINDOWS as u64).collect::<Vec<_>>());
    let last = SessionFile::new(path, policy()).load().unwrap().unwrap();
    assert_eq!(last.views.len(), WINDOWS);
}
