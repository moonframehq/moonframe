#![allow(clippy::unwrap_used)]
use {
    super::{fixture, notes, player, profile, workbench::Host},
    moonframe_core::{Data, SHELL, Workspace},
    moonframe_providers::{Event, Handle, Native},
    std::{
        env, fs,
        path::Path,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

#[test]
#[ignore = "child entry point for the private socket pair"]
fn isolated_player() {
    if env::var_os("WORKBENCH_CHILD").is_some() {
        assert_eq!(player::serve(true), std::process::ExitCode::SUCCESS)
    }
}

struct Desk {
    ws: Workspace,
    events: mpsc::Receiver<Event>,
    provider: Host,
    ui: Handle,
    notes: Box<dyn Native>,
    editor: Handle,
    history: Vec<Data>,
}

impl Desk {
    fn new(data: &Path) -> Self {
        let root = profile(data).unwrap();
        let ws = Workspace::open(root.clone(), false);
        let (tx, events) = mpsc::channel();
        let handler = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let ui = Handle::new("workbench", &root, Data::Nil, handler.clone());
        let editor = Handle::new("desktop_session", &root, Data::Nil, handler);
        let mut provider = Host::new(fixture(data).unwrap(), true);
        let mut notes = Box::new(notes(data).unwrap().provider(SHELL));
        provider.start(&ui).unwrap();
        notes.start(&editor).unwrap();
        let mut desk = Self {
            ws,
            events,
            provider,
            ui,
            notes,
            editor,
            history: vec![],
        };
        desk.flush();
        desk.until(|s|s.get("loaded")==Some(&Data::Bool(true)) && matches!(s.get("files"),Some(Data::List(rows)) if rows.iter().any(|r|word(r,"name")=="Pacific.wav" && r.get("wav")==Some(&true.into()))));
        desk
    }

    fn state(&self) -> Data {
        self.ws.slot(SHELL).unwrap().state().unwrap().unwrap()
    }

    fn flush(&mut self) {
        let slot = self.ws.slot(SHELL).unwrap();
        assert!(
            slot.error().is_none() && slot.view().is_some(),
            "{:?} {:?}",
            slot.error(),
            slot.broken()
        );
        assert!(
            slot.view_diagnostics(SHELL).is_empty(),
            "{:?}",
            slot.view_diagnostics(SHELL)
        );
        for (target, from, msg) in self.ws.take_outbox() {
            match target.as_str() {
                "workbench" => self.provider.receive(&self.ui, &from, msg),
                "desktop_session" => self.notes.receive(&self.editor, &from, msg),
                _ => panic!("unexpected provider {target}"),
            }
        }
    }

    fn send(&mut self, msg: Data) {
        self.history.push(msg.clone());
        self.ws.send(SHELL, SHELL, msg);
        self.flush();
    }

    fn until(&mut self, predicate: impl Fn(&Data) -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !predicate(&self.state()) {
            match self
                .events
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|e| panic!("{e}: {:?}", self.state()))
            {
                Event::Published { provider, data } => {
                    self.ws.set_host(&provider, data);
                },
                Event::Sent {
                    provider, to, msg, ..
                } => {
                    self.history.push(msg.clone());
                    self.ws.send(&provider, &to, msg);
                },
                _ => {},
            }
            self.flush()
        }
    }

    fn select(&mut self, name: &str) -> String {
        let key = row(&self.state(), "files", name, "key");
        self.send(Data::map([("select", key.clone().into())]));
        key
    }

    fn sound(&mut self, state: &str) {
        self.until(|s| s.get("sound").is_some_and(|v| word(v, "state") == state));
    }
}

fn word<'a>(data: &'a Data, key: &str) -> &'a str {
    data.get(key).and_then(Data::as_str).unwrap_or_default()
}
fn row(state: &Data, list: &str, name: &str, key: &str) -> String {
    let Some(Data::List(rows)) = state.get(list) else {
        return String::new();
    };
    rows.iter()
        .find(|r| word(r, "name") == name)
        .map(|r| word(r, key).to_owned())
        .unwrap_or_default()
}

#[test]
fn a_failed_scan_clears_the_selection_until_the_folder_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    desk.select("Pacific.wav");
    let name = data.to_str().unwrap();
    let error = Data::map([
        ("error", "private OS diagnostic".into()),
        ("partial", false.into()),
    ]);
    let scan = Data::map([
        ("path", name.into()),
        ("directories", Data::map([(name, error)])),
    ]);
    let catalog = super::cabinet::Catalog::default();
    let failure = catalog.listing(&data, &scan).unwrap();
    assert!(!format!("{failure:?}").contains("private OS diagnostic"));
    desk.send(failure);
    assert_eq!(desk.state().get("unavailable"), Some(&true.into()));
    assert!(word(&desk.state(), "selected").is_empty());
    // An empty Luau table round-trips as a map.
    assert!(matches!(desk.state().get("files"), Some(Data::Map(v)) if v.is_empty()));
    desk.ws.set_host("workbench", 99_i64.into());
    desk.flush();
    desk.until(|s| !row(s, "files", "Pacific.wav", "key").is_empty());
    assert_ne!(desk.state().get("unavailable"), Some(&true.into()));
}

#[test]
fn shell_requests_the_initial_listing_after_native_start() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let root = profile(&data).unwrap();
    let mut ws = Workspace::open(root, false);
    // A retained provider revision can arrive without any direct messages.
    ws.set_host("workbench", 1_i64.into());
    assert!(ws.take_outbox().iter().any(|(to, from, msg)| {
        to == "workbench" && from == SHELL && word(msg, "action") == "sync"
    }));
}

#[test]
fn cabinet_player_and_draft() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    desk.send(Data::map([
        ("typed", true.into()),
        ("value", "Listen again at 0:05".into()),
    ]));
    desk.until(|s| word(s.get("note").unwrap(), "state") == "dirty");
    desk.select("Pacific.wav");
    desk.send(Data::map([("action", "play".into())]));
    desk.sound("playing");
    let shelf = row(&desk.state(), "shelf", "Pacific.wav", "id");
    assert!(!shelf.is_empty());
    desk.select("Breakwater.wav");
    desk.send(Data::map([("control", "toggle".into())]));
    desk.sound("paused");
    desk.send(Data::map([
        ("control", "seek".into()),
        ("value", 120000_i64.into()),
    ]));
    desk.until(|s| s.get("sound").unwrap().get("position") == Some(&120000_i64.into()));
    assert_eq!(word(&desk.state(), "title"), "Pacific.wav");
    desk.send(Data::map([("action", "cite".into()), ("id", shelf.into())]));
    desk.until(|s| word(s, "text").contains("Pacific.wav"));
    desk.notes.tick(&desk.editor);
    #[cfg(feature = "capture")]
    capture(&desk, &data);
    desk.send(Data::map([("control", "resume".into())]));
    desk.sound("playing");
    desk.send(Data::map([("control", "stop".into())]));
    desk.sound("cancelled");
    drop(desk);
    let mut restored = Desk::new(&data);
    assert!(word(&restored.state(), "text").contains("Pacific.wav"));
    assert!(word(restored.state().get("sound").unwrap(), "op").is_empty());
    restored.send(Data::map([("note", "save".into())]));
    restored.until(|s| word(s.get("note").unwrap(), "state") == "clean");
    assert!(
        fs::read_to_string(data.join("Listening notes.md"))
            .unwrap()
            .contains("Listen again")
    );
}

#[test]
fn changed_files_refuse_old_references() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    desk.select("Read me.txt");
    desk.send(Data::map([("action", "play".into())]));
    assert_eq!(word(&desk.state(), "error"), "unsupported");
    let key = desk.select("Pacific.wav");
    desk.send(Data::map([("action", "stage".into())]));
    desk.until(|s| !row(s, "shelf", "Pacific.wav", "id").is_empty());
    let id = row(&desk.state(), "shelf", "Pacific.wav", "id");
    fs::write(data.join("Recordings/Pacific.wav"), b"not a wave").unwrap();
    desk.send(Data::map([
        ("action", "listen".into()),
        ("id", id.clone().into()),
    ]));
    desk.until(|s| word(s, "error") == "stale");
    desk.send(Data::map([("action", "remove".into()), ("id", id.into())]));
    desk.until(|s| {
        row(s, "shelf", "Pacific.wav", "id").is_empty()
            && !row(s, "files", "Pacific.wav", "key").is_empty()
            && row(s, "files", "Pacific.wav", "key") != key
    });
    desk.select("Pacific.wav");
    desk.send(Data::map([("action", "play".into())]));
    desk.sound("failed");
    assert_eq!(word(&desk.state(), "error"), "invalid");
}

#[cfg(feature = "capture")]
fn capture(desk: &Desk, data: &Path) {
    use moonframe_core::entries::{CheckOptions, RootPolicy};
    let Some(out) = env::var_os("WORKBENCH_SHOT") else {
        return;
    };
    let root = data.join("apps/desktop-workbench");
    // render_entry supplies its own shell. Mount an unchanged view with
    // the shell-only metadata removed, then replay the real event stream.
    let entry = data.join("capture");
    fs::create_dir(&entry).unwrap();
    let source = fs::read_to_string(root.join("main.luau")).unwrap();
    let source = source
        .lines()
        .filter(|line| !line.starts_with("\tabout =") && !line.starts_with("\twindow ="))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(entry.join("main.luau"), source).unwrap();
    let options = CheckOptions {
        roots: Some(root.clone().into()),
        app: vec![Data::map([(
            "desktop_session",
            desk.ws.host_value("desktop_session").unwrap().clone(),
        )])],
        messages: desk.history.clone(),
        ..Default::default()
    };
    let image =
        moonframe::render_entry(&entry, &RootPolicy::default(), &options, (1040., 760.)).unwrap();
    let snapshot = image.snapshot.unwrap();
    assert_eq!(snapshot.error, None);
    assert!(
        snapshot.diagnostics.is_empty(),
        "{:?}",
        snapshot.diagnostics
    );
    let rendered = snapshot.state.unwrap();
    for field in ["text", "title", "sound", "selected", "shelf"] {
        assert_eq!(rendered.get(field), desk.state().get(field), "{field}");
    }
    fs::write(out, image.png).unwrap();
}

#[test]
fn only_the_owner_can_operate_the_live_shelf() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    let key = desk.select("Pacific.wav");
    let stage = Data::map([("action", "stage".into()), ("key", key.into())]);
    let (tx, rx) = mpsc::channel();
    let spy = Handle::new(
        "workbench",
        &data,
        Data::Nil,
        Arc::new(move |event| tx.send(event).unwrap()),
    );
    desk.provider.receive(&spy, "stranger", stage.clone());
    assert!(rx.try_recv().is_err());
    assert!(!desk.provider.needs_tick());
    desk.send(stage);
    desk.until(|s| !word(s, "pinned").is_empty());
    desk.send(Data::map([("action", "listen".into())]));
    desk.sound("playing");
    let op = word(desk.state().get("sound").unwrap(), "op").to_owned();
    desk.provider.receive(
        &desk.ui,
        SHELL,
        Data::map([("action", "pause".into()), ("op", "other".into())]),
    );
    desk.until(|s| word(s, "error") == "stale");
    desk.send(Data::map([("action", "play".into())]));
    desk.until(|s| word(s, "error") == "busy");
    assert_eq!(word(desk.state().get("sound").unwrap(), "op"), op);
    desk.send(Data::map([("control", "pause".into())]));
    desk.sound("paused");
    desk.send(Data::map([("control", "stop".into())]));
    desk.sound("cancelled");
    desk.send(Data::map([("action", "remove".into())]));
    desk.until(|s| word(s, "pinned").is_empty());
    assert!(data.join("Recordings/Pacific.wav").is_file());
}
