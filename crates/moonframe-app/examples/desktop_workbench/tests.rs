#![allow(clippy::unwrap_used)]
// keep-sorted start
mod review;
mod search;
// keep-sorted end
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
        self.pump(|desk| predicate(&desk.state()));
    }

    fn pump(&mut self, predicate: impl Fn(&Desk) -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !predicate(self) {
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
                    if to == SHELL {
                        self.history.push(msg.clone());
                    }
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

impl Desk {
    fn controls(&self) -> Data {
        let slot = self.ws.slot("controls").unwrap();
        assert!(slot.error().is_none(), "{:?}", slot.error());
        assert!(
            slot.view_diagnostics("controls").is_empty(),
            "{:?}",
            slot.view_diagnostics("controls")
        );
        slot.state().unwrap().unwrap()
    }

    fn key(&mut self, target: &str, key: &str, modified: bool) {
        let pressed = moonframe_core::Pressed {
            key,
            text: None,
            shift: modified,
            cmd: modified,
            ctrl: false,
            alt: false,
        };
        let msg = self
            .ws
            .slot(target)
            .unwrap()
            .keys()
            .unwrap()
            .message(None, &pressed, true, false)
            .unwrap()
            .clone();
        self.ws
            .dispatch(target, &moonframe_core::Action::Send { to: None, msg });
        self.flush();
    }

    fn detach(&mut self) -> Data {
        self.key(SHELL, "d", true);
        let requests = self.ws.take_requests();
        let [
            (
                _,
                moonframe_core::Request::Window(moonframe_core::WindowRequest::Open {
                    name,
                    closed: Some(closed),
                    ..
                }),
            ),
        ] = requests.as_slice()
        else {
            panic!("{requests:?}")
        };
        assert_eq!(name, "controls");
        self.ws.set_mod_window(name, Some(Default::default()));
        self.pump(|desk| {
            desk.controls()
                .get("sound")
                .is_some_and(|t| !word(t, "mount").is_empty())
        });
        closed.clone()
    }

    fn closed(&mut self, reply: Data) {
        use moonframe_core::{Request, WindowRequest};
        assert!(matches!(
            self.ws.take_requests().as_slice(),
            [(_, Request::Window(WindowRequest::Close(name)))] if name == "controls"
        ));
        self.ws.set_mod_window("controls", None);
        self.send(reply);
        assert_eq!(self.state().get("detached"), Some(&false.into()));
    }
}

#[test]
fn live_controls() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    desk.select("Pacific.wav");
    desk.send(Data::map([("action", "play".into())]));
    desk.sound("playing");
    // An inter-mod message cannot masquerade as the detach gesture.
    desk.ws.send(
        "stranger",
        SHELL,
        Data::map([("action", "desktop.detach".into())]),
    );
    assert!(desk.ws.take_requests().is_empty());
    assert!(desk.ws.take_outbox().is_empty());
    let closed = desk.detach();
    desk.key("controls", "p", true);
    desk.sound("paused");
    desk.pump(|desk| word(desk.controls().get("sound").unwrap(), "state") == "paused");
    let old = desk.controls().get("sound").unwrap().clone();
    let before = old.get("position").unwrap().as_i64().unwrap();
    desk.key("controls", "right", false);
    desk.pump(|desk| {
        desk.controls().get("sound").unwrap().get("position") == Some(&(before + 120000).into())
    });
    desk.key("controls", "h", true);
    let hidden = desk.controls();
    assert_eq!(hidden.get("hidden"), Some(&true.into()));
    desk.send(Data::map([
        ("control", "seek".into()),
        ("value", 240000_i64.into()),
    ]));
    desk.until(|s| s.get("sound").unwrap().get("position") == Some(&240000_i64.into()));
    assert_eq!(desk.controls(), hidden);
    desk.key("controls", "h", true);
    desk.pump(|desk| {
        desk.controls().get("sound").unwrap().get("position") == Some(&240000_i64.into())
    });
    #[cfg(feature = "capture")]
    capture_controls(&desk, &data);
    desk.key(SHELL, "d", true);
    desk.closed(closed.clone());
    let previous = closed;
    let closed = desk.detach();
    desk.send(previous);
    assert_eq!(desk.state().get("detached"), Some(&true.into()));
    let now = desk.controls().get("sound").unwrap().clone();
    assert_ne!(word(&old, "mount"), word(&now, "mount"));
    let request = |t: &Data, version: i64| {
        Data::map([
            ("mount", word(t, "mount").into()),
            ("op", word(t, "op").into()),
            ("revision", word(t, "revision").into()),
            ("version", version.into()),
            ("action", "resume".into()),
        ])
    };
    desk.provider
        .receive(&desk.ui, "controls", request(&old, 1));
    desk.provider
        .receive(&desk.ui, "controls", request(&now, 2));
    desk.provider
        .receive(&desk.ui, "stranger", request(&now, 1));
    // A subsequent legitimate seek provides a barrier on the child socket.
    desk.key("controls", "left", false);
    desk.until(|s| s.get("sound").unwrap().get("position") == Some(&120000_i64.into()));
    assert_eq!(word(desk.state().get("sound").unwrap(), "state"), "paused");
    desk.pump(|desk| {
        desk.controls().get("sound").unwrap().get("position") == Some(&120000_i64.into())
    });
    desk.key("controls", "p", true);
    desk.sound("playing");
    desk.key("controls", "escape", false);
    desk.closed(closed);
    let after = desk.controls();
    desk.until(|s| {
        s.get("sound")
            .unwrap()
            .get("position")
            .and_then(Data::as_i64)
            .is_some_and(|p| p > 130000)
    });
    assert_eq!(after, desk.controls());
    assert_eq!(
        word(desk.state().get("sound").unwrap(), "op"),
        word(&old, "op")
    );
    let closed = desk.detach();
    desk.send(Data::map([("control", "stop".into())]));
    desk.sound("cancelled");
    desk.closed(closed);
    assert!(desk.events.try_iter().all(|event| !matches!(event,
        Event::Sent { msg, .. } if msg.get("problem").is_some()
    )));
}

#[cfg(feature = "capture")]
fn capture_controls(desk: &Desk, data: &Path) {
    use moonframe_core::entries::{CheckOptions, RootPolicy};
    let Some(dir) = env::var_os("CONTROLS_SHOTS") else {
        return;
    };
    let root = data.join("apps/desktop-workbench");
    for (name, source, state, size) in [
        (
            "detached",
            "mods/controls/main.luau",
            desk.controls(),
            (380., 182.),
        ),
        ("room", "main.luau", desk.state(), (1040., 760.)),
    ] {
        let entry = data.join(name);
        fs::create_dir(&entry).unwrap();
        // Capture the real view at this exact live state. Only the test entry
        // accepts restored state. The app never restores mount authority.
        let source = fs::read_to_string(root.join(source)).unwrap().replace(
            "local state: State = {",
            "if previous then return previous end\n local state: State = {",
        );
        fs::write(
            entry.join("main.luau"),
            source
                .lines()
                .filter(|line| !line.starts_with("\tabout =") && !line.starts_with("\twindow ="))
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        let options = CheckOptions {
            roots: Some(root.clone().into()),
            state: vec![state.clone()],
            ..Default::default()
        };
        let image =
            moonframe::render_entry(&entry, &RootPolicy::default(), &options, size).unwrap();
        let snapshot = image.snapshot.unwrap();
        assert_eq!(snapshot.error, None);
        assert!(
            snapshot.diagnostics.is_empty(),
            "{:?}",
            snapshot.diagnostics
        );
        assert_eq!(snapshot.state.unwrap().get("sound"), state.get("sound"));
        fs::write(Path::new(&dir).join(format!("15-{name}.png")), image.png).unwrap();
    }
}

/// CPU only. Compare two versions of the shell in the same process without
/// touching the real app profile or starting a provider.
#[test]
#[ignore = "timing of playback progress through the Luau view"]
fn progress_view_bench() {
    let dir = tempfile::tempdir().unwrap();
    let root = profile(dir.path()).unwrap();
    let path = root.join("main.luau");
    let current = fs::read(&path).unwrap();
    let mut variants = Vec::new();
    if let Some(old) = env::var_os("WORKBENCH_BASELINE") {
        variants.push(("before", fs::read(old).unwrap()));
    }
    variants.push(("current", current));
    for (label, source) in variants {
        fs::write(&path, source).unwrap();
        let mut ws = Workspace::open(root.clone(), false);
        ws.set_host(
            super::review::NAME,
            super::review::Driver::initial(path.clone()),
        );
        ws.send(
            "workbench",
            SHELL,
            Data::map([("op", "preview".into()), ("state", "opening".into())]),
        );
        let mut times = Vec::new();
        for step in 1..=500_i64 {
            let msg = Data::map([
                ("op", "preview".into()),
                ("state", "playing".into()),
                ("duration", 480000_i64.into()),
                ("rate", 24000_i64.into()),
                ("position", (step * 480).into()),
                ("seek_epoch", 0_i64.into()),
            ]);
            let start = Instant::now();
            ws.send("workbench", SHELL, msg);
            times.push(start.elapsed());
        }
        let slot = ws.slot(SHELL).unwrap();
        assert!(slot.error().is_none() && slot.view().is_some());
        assert_eq!(
            slot.state_field("sound").unwrap().get("position"),
            Some(&240000_i64.into())
        );
        let first = times[0];
        times.sort_unstable();
        println!(
            "{label} first {first:?}, p50 {:?}, p95 {:?}, p99 {:?}, misses {}",
            times[249],
            times[474],
            times[494],
            times.iter().filter(|t| t.as_micros() > 8333).count()
        );
    }
}

#[test]
fn reload_rotates_only_a_live_detached_mount() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    desk.select("Pacific.wav");
    desk.send(Data::map([("action", "play".into())]));
    desk.sound("playing");
    desk.send(Data::map([("control", "pause".into())]));
    desk.sound("paused");
    let closed = desk.detach();
    let saved = desk.controls();
    let old = saved.get("sound").unwrap();
    let op = word(old, "op");
    let position = old.get("position").unwrap().as_i64().unwrap();

    // Reload both VMs while paused. No progress event can rescue the handshake.
    desk.ws.reload();
    assert!(desk.controls().get("sound").is_none());
    assert_eq!(desk.state().get("detached"), Some(&true.into()));
    assert_eq!(word(desk.state().get("sound").unwrap(), "op"), op);
    assert!(desk.ws.take_requests().is_empty());
    desk.ws.send("workbench", "controls", old.clone());
    assert!(desk.controls().get("sound").is_none());
    desk.flush();
    desk.pump(|d| d.controls().get("sound").is_some());
    let fresh = desk.controls().get("sound").unwrap().clone();
    assert_ne!(word(&fresh, "mount"), word(old, "mount"));
    assert_eq!(word(&fresh, "op"), op);
    assert_eq!(word(&fresh, "state"), "paused");
    let reconnect = |generation: i64| {
        Data::map([
            ("action", "reconnect".into()),
            ("op", op.into()),
            ("ticket", old.get("ticket").unwrap().clone()),
            ("version", 1_i64.into()),
            ("generation", generation.into()),
        ])
    };
    desk.provider.receive(&desk.ui, "controls", reconnect(1));
    desk.provider.receive(&desk.ui, "stranger", reconnect(2));
    desk.ws.send("workbench", "controls", old.clone());
    assert_eq!(desk.controls().get("sound"), Some(&fresh));
    desk.provider.receive(
        &desk.ui,
        "controls",
        Data::map([
            ("action", "resume".into()),
            ("op", op.into()),
            ("version", 1_i64.into()),
            ("mount", word(old, "mount").into()),
            ("revision", word(old, "revision").into()),
        ]),
    );
    desk.key("controls", "right", false);
    desk.until(|s| s.get("sound").unwrap().get("position") == Some(&(position + 120000).into()));
    assert_eq!(word(desk.state().get("sound").unwrap(), "state"), "paused");

    desk.key("controls", "h", true);
    desk.ws.reload();
    desk.flush();
    desk.pump(|d| d.controls().get("sound").is_some());
    let hidden = desk.controls();
    assert_eq!(hidden.get("hidden"), Some(&true.into()));
    assert!(hidden.get("sound").unwrap().get("position").is_none());
    assert_ne!(
        word(hidden.get("sound").unwrap(), "mount"),
        word(&fresh, "mount")
    );
    desk.send(Data::map([
        ("control", "seek".into()),
        ("value", 240000_i64.into()),
    ]));
    desk.until(|s| s.get("sound").unwrap().get("position") == Some(&240000_i64.into()));
    assert_eq!(desk.controls(), hidden);
    desk.key("controls", "h", true);
    desk.pump(|d| d.controls().get("sound").unwrap().get("position") == Some(&240000_i64.into()));
    desk.key(SHELL, "d", true);
    desk.closed(closed);
    desk.provider.receive(&desk.ui, "controls", reconnect(3));
    // Replaying the original shell grant must not reopen a closed view.
    desk.provider.receive(
        &desk.ui,
        SHELL,
        Data::map([
            ("action", "mount".into()),
            ("op", op.into()),
            ("version", 1_i64.into()),
            ("ticket", old.get("ticket").unwrap().clone()),
        ]),
    );
    assert!(
        !desk
            .events
            .try_iter()
            .any(|e| matches!(e,Event::Sent{to,..} if to=="controls"))
    );
    desk.send(Data::map([("control", "stop".into())]));
    desk.sound("cancelled");

    // A first load from saved state is distinct from hot reload.
    desk.ws.restart("controls", Some(saved));
    assert!(desk.controls().get("sound").is_none());
    assert!(desk.ws.take_outbox().is_empty());
}

#[test]
fn either_window_rejects_steps_from_before_the_other_windows_seek() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    desk.select("Pacific.wav");
    desk.send(Data::map([("action", "play".into())]));
    desk.sound("playing");
    desk.send(Data::map([("control", "pause".into())]));
    desk.sound("paused");
    desk.detach();
    let initial = desk
        .state()
        .get("sound")
        .unwrap()
        .get("position")
        .unwrap()
        .as_i64()
        .unwrap();
    for (index, (first, second)) in [(SHELL, "controls"), ("controls", SHELL)]
        .into_iter()
        .enumerate()
    {
        let target = initial + (index as i64 + 1) * 120_000;
        // Keep both Luau views on the old snapshot until both commands
        // have reached the provider, regardless of the reader's timing.
        desk.key(first, "right", first == SHELL);
        desk.key(second, "left", second == SHELL);
        // An absolute no-op follows both on the same socket. Any accepted
        // stale click would appear as an extra acknowledgement before it.
        let epoch = (index as i64 + 1) * 2;
        desk.send(Data::map([
            ("control", "seek".into()),
            ("value", target.into()),
        ]));
        desk.until(|s| s.get("sound").unwrap().get("seek_epoch") == Some(&epoch.into()));
        for state in [desk.state(), desk.controls()] {
            assert_eq!(
                state.get("sound").unwrap().get("position"),
                Some(&target.into())
            );
        }
    }
    desk.send(Data::map([("control", "stop".into())]));
    desk.sound("cancelled");
}
