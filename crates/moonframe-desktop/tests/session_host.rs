//! The host provider under the real demo and the real Cabinet, restarted from
//! what is on disk. No window, screen or sound device.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{AppLayer, Data, Persist, Roots, Workspace},
    moonframe_desktop::{
        Documents, DraftStore, EntryId, Error, FieldKind, FileDocuments, FileDrafts, HostId, Kind,
        ObjectId, ObjectRef, ProviderId, Revision, SessionFile, SessionPolicy, ViewSchema,
    },
    moonframe_providers::{
        Event, Handle, Native,
        desktop::session::{DesktopSessionHost, SessionSource},
        from_json,
    },
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        fs,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc::{self, Receiver},
        },
        thread,
        time::{Duration, Instant},
    },
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// State that outlives a workspace, as the host's store does.
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<BTreeMap<String, Data>>>);

impl Persist for Kept {
    fn state(&self, key: &str) -> Option<Data> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn states(&self, prefix: &str) -> BTreeMap<String, Data> {
        let mut states = self.0.lock().unwrap().clone();
        states.retain(|key, _| key.starts_with(prefix));
        states
    }

    fn save_state(&self, key: &str, value: &Data) {
        self.0.lock().unwrap().insert(key.into(), value.clone());
    }

    fn topics(&self) -> BTreeMap<String, Data> {
        BTreeMap::new()
    }

    fn save_topic(&self, _: &str, _: &Data) {}
}

struct App {
    ws: Workspace,
    providers: BTreeMap<String, (Box<dyn Native>, Handle)>,
    events: Receiver<Event>,
    /// Messages to providers this test does not run.
    other: Vec<(String, Data)>,
}

impl App {
    fn start(
        app: &str,
        keep: Vec<String>,
        kept: Kept,
        providers: Vec<(&str, Box<dyn Native>, Value)>,
    ) -> Self {
        let roots = Roots::bundled(root().join("app"), vec![], AppLayer {
            path: root().join("examples").join(app),
            keep,
        });
        let ws = Workspace::open_with(roots, false, Some(Box::new(kept)));
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let (sender, events) = mpsc::channel();
        let providers = providers
            .into_iter()
            .map(|(name, mut provider, settings)| {
                let sender = sender.clone();
                let handle = Handle::new(
                    name,
                    &root(),
                    from_json(&settings).unwrap(),
                    Arc::new(move |event| {
                        let _ = sender.send(event);
                    }),
                );
                provider.start(&handle).unwrap();
                (name.to_owned(), (provider, handle))
            })
            .collect();
        let mut app = Self {
            ws,
            providers,
            events,
            other: Vec::new(),
        };
        app.settle();
        app
    }

    fn step(&mut self) -> bool {
        let mut moved = false;
        for (target, from, msg) in self.ws.take_outbox() {
            moved = true;
            match self.providers.get_mut(&target) {
                Some((provider, handle)) => provider.receive(handle, &from, msg),
                None => self.other.push((target, msg)),
            }
        }
        while let Ok(event) = self.events.try_recv() {
            moved = true;
            match event {
                Event::Published { provider, data, .. } => {
                    self.ws.set_host(&provider, data);
                },
                Event::Sent {
                    provider, to, msg, ..
                } => self.ws.send(&provider, &to, msg),
                _ => {},
            }
        }
        assert!(self.ws.problems().is_empty(), "{:?}", self.ws.problems());
        moved
    }

    fn settle(&mut self) {
        while self.step() {}
    }

    fn until(&mut self, what: &str, done: impl Fn(&Data) -> bool, owner: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.settle();
            if done(&self.state(owner)) {
                return;
            }
            assert!(Instant::now() < deadline, "{what}: {:?}", self.state(owner));
            for (provider, handle) in self.providers.values_mut() {
                if provider.needs_tick() {
                    provider.tick(handle);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn act(&mut self, owner: &str, msg: Value) {
        self.ws.send(owner, owner, from_json(&msg).unwrap());
        self.settle();
    }

    fn state(&self, owner: &str) -> Data {
        let slot = match owner {
            "shell" => Some(self.ws.shell()),
            owner => self.ws.slot(owner),
        };
        slot.unwrap().state().unwrap().unwrap()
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

/// A recording the app may show only once the person allowed it.
#[derive(Default)]
struct Recording {
    allowed: AtomicBool,
    offline: AtomicBool,
    asked: AtomicUsize,
}

impl SessionSource for Recording {
    fn reopen(&self, object: &ObjectRef, asked: bool) -> Result<ObjectRef, Error> {
        if self.offline.load(Ordering::Relaxed) {
            return Err(Error::Unavailable);
        }
        if asked {
            self.asked.fetch_add(1, Ordering::Relaxed);
            self.allowed.store(true, Ordering::Relaxed);
        }
        if self.allowed.load(Ordering::Relaxed) {
            Ok(object.clone())
        } else {
            Err(Error::Denied)
        }
    }
}

fn host_id(id: &str) -> HostId {
    HostId::new(id).unwrap()
}

fn provider_id(id: &str) -> ProviderId {
    ProviderId::new(id).unwrap()
}

fn object(provider: &str, kind: Kind) -> ObjectRef {
    ObjectRef {
        origin: host_id("demo"),
        provider: provider_id(provider),
        kind,
        id: ObjectId::new(provider).unwrap(),
        revision: Revision::new("1").unwrap(),
    }
}

/// The demo's host over the files in `dir`.
fn demo(dir: &Path, recording: &Arc<Recording>) -> App {
    let files = Arc::new(FileDocuments::new());
    files.bind(
        ObjectId::new("notes").unwrap(),
        dir.join("Private diary.md"),
    );
    files.bind(ObjectId::new("copy").unwrap(), dir.join("Copy.md"));
    let drafts: Arc<dyn DraftStore> = Arc::new(FileDrafts::open(dir.join("drafts")).unwrap());
    let documents = Documents::new(
        host_id("demo"),
        provider_id("notes"),
        Kind::text(),
        files,
        Some(drafts),
    );
    let mut policy = SessionPolicy::new();
    policy.allow_provider(host_id("demo"), provider_id("notes"));
    policy.allow_provider(host_id("demo"), provider_id("audio"));
    policy
        .allow_view(ViewSchema::new("note.editor", 1).unwrap())
        .unwrap();
    policy
        .allow_view(
            ViewSchema::new("player.transport", 1)
                .unwrap()
                .field("position", FieldKind::Number),
        )
        .unwrap();
    let host = DesktopSessionHost::new(SessionFile::new(dir.join("session.json"), policy))
        .with_object(EntryId::new("note").unwrap(), object("notes", Kind::text()))
        .with_object(
            EntryId::new("song").unwrap(),
            object("audio", Kind::audio()),
        )
        .with_documents(host_id("demo"), provider_id("notes"), documents)
        .with_source(host_id("demo"), provider_id("audio"), recording.clone())
        .with_save_target(Arc::new(|_| ObjectId::new("copy").ok()));
    App::start("desktop-session", vec![], Kept::default(), vec![(
        "desktop_session",
        Box::new(host.provider("shell")),
        json!({}),
    )])
}

fn sound(app: &App) -> Vec<String> {
    app.other
        .iter()
        .map(|(_, msg)| format!("{msg:?}"))
        .collect()
}

#[test]
fn the_demo_comes_back_silent_with_its_draft_and_asks_before_the_recording() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let note = dir.join("Private diary.md");
    fs::write(&note, "Dear diary").unwrap();
    let recording = Arc::new(Recording::default());
    let mut app = demo(dir, &recording);
    let state = app.state("shell");
    assert_eq!(at(&state, "ready"), &Data::Bool(true), "{state:?}");
    assert_eq!(word(&state, "text"), "Dear diary");
    assert_eq!(word(&state, "song.status"), "denied");
    assert_eq!(recording.asked.load(Ordering::Relaxed), 0);
    app.act("shell", json!({ "authorize": "song" }));
    assert_eq!(word(&app.state("shell"), "song.status"), "ready");

    // Two edits in flight before the first answer.
    for text in ["Dear diary,", "Dear diary, today"] {
        let msg = from_json(&json!({ "typed": true, "value": text })).unwrap();
        app.ws.send("shell", "shell", msg);
    }
    app.settle();
    assert_eq!(word(&app.state("shell"), "note.state"), "dirty");
    app.act("shell", json!({ "note": "save" }));
    assert_eq!(word(&app.state("shell"), "note.state"), "clean");
    assert_eq!(fs::read_to_string(&note).unwrap(), "Dear diary, today");
    app.act("shell", json!({ "typed": true, "value": "unsaved" }));
    app.ws.set_host(
        "session_player",
        from_json(&json!({ "playing": false, "position": 96000 })).unwrap(),
    );
    app.settle();
    drop(app);

    let saved = fs::read_to_string(dir.join("session.json")).unwrap();
    for private in ["diary", "unsaved", "Private", "session.json", ".md"] {
        assert!(!saved.contains(private), "{private} in {saved}");
    }

    // The next launch has no permission for the recording.
    let recording = Arc::new(Recording::default());
    let mut app = demo(dir, &recording);
    let state = app.state("shell");
    assert_eq!(word(&state, "text"), "unsaved", "recovered");
    assert_eq!(word(&state, "note.state"), "dirty");
    assert_eq!(fs::read_to_string(&note).unwrap(), "Dear diary, today");
    assert_eq!(at(&state, "position").as_f64(), Some(96000.));
    assert_eq!(word(&state, "song.status"), "denied");
    assert_eq!(recording.asked.load(Ordering::Relaxed), 0);
    assert_eq!(sound(&app), Vec::<String>::new(), "nothing played");
    app.act("shell", json!({ "authorize": "song" }));
    assert_eq!(recording.asked.load(Ordering::Relaxed), 1);
    assert_eq!(sound(&app), Vec::<String>::new(), "allowing is not playing");
    app.act("shell", json!({ "sound": "play" }));
    assert_eq!(sound(&app).len(), 1);

    // Someone else edits the file. The draft stays until a choice.
    fs::write(&note, "theirs").unwrap();
    app.act("shell", json!({ "note": "save" }));
    let state = app.state("shell");
    assert_eq!(word(&state, "note.state"), "conflict");
    assert_eq!(word(&state, "text"), "unsaved");
    assert_eq!(fs::read_to_string(&note).unwrap(), "theirs");
    app.act("shell", json!({ "note": "save_as" }));
    assert_eq!(word(&app.state("shell"), "note.state"), "clean");
    assert_eq!(fs::read_to_string(dir.join("Copy.md")).unwrap(), "unsaved");
    drop(app);

    // The copy is the document now, and it is gone. So is the audio app.
    fs::remove_file(dir.join("Copy.md")).unwrap();
    recording.offline.store(true, Ordering::Relaxed);
    let app = demo(dir, &recording);
    let state = app.state("shell");
    assert_eq!(word(&state, "note.status"), "missing");
    assert_eq!(word(&state, "song.status"), "offline");
    assert_eq!(
        at(&state, "position").as_f64(),
        Some(96000.),
        "layout stays"
    );
    drop(app);

    // Offline entries survive that launch's own checkpoint.
    fs::write(dir.join("Copy.md"), "back").unwrap();
    recording.offline.store(false, Ordering::Relaxed);
    let state = demo(dir, &recording).state("shell");
    assert_eq!(word(&state, "text"), "back");
    assert_eq!(word(&state, "song.status"), "ready");
}

#[test]
fn a_newer_session_is_shown_as_such_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("Private diary.md"), "text").unwrap();
    let newer = r#"{ "format": "moonframe.session", "version": 99 }"#;
    fs::write(dir.join("session.json"), newer).unwrap();
    let mut app = demo(dir, &Arc::default());
    app.act("shell", json!({ "typed": true, "value": "still works" }));
    app.act("shell", json!({ "note": "save" }));
    let state = app.state("shell");
    assert_eq!(word(&state, "problem"), "unsupported");
    assert_eq!(
        fs::read_to_string(dir.join("Private diary.md")).unwrap(),
        "still works"
    );
    assert_eq!(fs::read_to_string(dir.join("session.json")).unwrap(), newer);
}

fn cabinet(dir: &Path, session: Option<&Path>, kept: &Kept) -> App {
    let mut providers: Vec<(&str, Box<dyn Native>, Value)> = vec![(
        "fs",
        moonframe_fs::native(),
        json!({ "start": dir, "writers": ["browser", "sidebar", "statusbar"], "file_exchange": "browser" }),
    )];
    if let Some(session) = session {
        let mut policy = SessionPolicy::new();
        policy
            .allow_view(ViewSchema::new("cabinet.tabs", 1).unwrap().anchors())
            .unwrap();
        let host = DesktopSessionHost::new(SessionFile::new(session, policy));
        providers.push((
            "desktop_session",
            Box::new(host.provider("tabs")),
            json!({}),
        ));
    }
    let mut app = App::start("cabinet", vec![], kept.clone(), providers);
    app.until("first folder", |tabs| !paths(tabs)[0].is_empty(), "tabs");
    app
}

fn paths(tabs: &Data) -> Vec<String> {
    let Data::List(tabs) = at(tabs, "tabs") else {
        return vec![];
    };
    tabs.iter().map(|tab| word(tab, "path")).collect()
}

fn idle(tabs: &Data) -> bool {
    at(tabs, "pending") == &Data::Bool(false)
}

#[test]
fn cabinet_tabs_return_by_opaque_key_with_paths_kept_out_of_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let session = dir.path().join("session.json");
    let home = dir.path().canonicalize().unwrap().join("home");
    let (alpha, beta) = (home.join("Alpha"), home.join("Beta"));
    for folder in [&alpha, &beta] {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("file.txt"), "x").unwrap();
    }
    let kept = Kept::default();
    let mut app = cabinet(&home, Some(&session), &kept);
    for folder in [&alpha, &beta] {
        app.act("tabs", json!("new-tab"));
        app.until("new tab", idle, "tabs");
        app.act("browser", json!({ "go": folder }));
        let wanted = folder.to_str().unwrap().to_owned();
        app.until("folder", |tabs| paths(tabs).contains(&wanted), "tabs");
    }
    app.act("tabs", json!("prev-tab"));
    app.until("middle tab", idle, "tabs");
    let before = paths(&app.state("tabs"));
    assert_eq!(before.len(), 3);
    drop(app);

    let saved = fs::read_to_string(&session).unwrap();
    for private in ["Alpha", "Beta", "home", "/"] {
        assert!(!saved.contains(private), "{private} in {saved}");
    }

    let app = {
        let mut app = cabinet(&home, Some(&session), &kept);
        app.until(
            "restored",
            |tabs| idle(tabs) && paths(tabs).len() == 3,
            "tabs",
        );
        app
    };
    let tabs = app.state("tabs");
    assert_eq!(paths(&tabs), before);
    assert_eq!(at(&tabs, "current").as_f64(), Some(2.));
    assert_eq!(
        word(&app.state("browser"), "current"),
        alpha.to_str().unwrap()
    );
    drop(app);

    // A folder of a tab in the background is gone. The tab waits for a click.
    fs::remove_dir_all(&beta).unwrap();
    let mut app = cabinet(&home, Some(&session), &kept);
    app.until(
        "restored",
        |tabs| idle(tabs) && paths(tabs).len() == 3,
        "tabs",
    );
    assert_eq!(paths(&app.state("tabs")), before);
    drop(app);

    // Without the host Cabinet opens one tab, as it always has.
    let app = cabinet(&home, None, &kept);
    assert_eq!(paths(&app.state("tabs")).len(), 1);
    drop(app);

    // The session file alone, on another machine, names nothing.
    let mut app = cabinet(&home, Some(&session), &Kept::default());
    app.settle();
    assert_eq!(paths(&app.state("tabs")), [home.to_str().unwrap()]);
}
