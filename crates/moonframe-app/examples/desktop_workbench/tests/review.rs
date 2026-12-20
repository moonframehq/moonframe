use super::{
    super::review::{Driver, NAME},
    *,
};

struct Room {
    desk: Desk,
    driver: Driver,
    updates: mpsc::Receiver<Event>,
    ui: Handle,
}

impl Room {
    fn new(data: &Path) -> Self {
        let mut desk = Desk::new(data);
        let root = data.join("apps/desktop-workbench");
        let mut driver = Driver::new(&mut desk.ws, root.join("main.luau"));
        let (tx, updates) = mpsc::channel();
        let ui = Handle::new(
            NAME,
            &root,
            Data::Nil,
            Arc::new(move |e| tx.send(e).unwrap()),
        );
        driver.output.start(&ui).unwrap();
        assert!(!driver.output.needs_tick());
        let mut room = Self {
            desk,
            driver,
            updates,
            ui,
        };
        room.draw();
        room
    }

    fn draw(&mut self) {
        let Event::Published { provider, data } = self.updates.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(provider, NAME);
        self.desk.ws.set_host(&provider, data);
        self.desk.flush();
    }

    fn layout(&self) -> &Data {
        self.desk.ws.host_value(NAME).unwrap()
    }

    fn serial(&self) -> u64 {
        word(self.layout(), "serial").parse().unwrap()
    }

    fn key(&mut self, key: &'static str) {
        assert!(self.driver.press(&self.desk.ws, key));
        self.draw();
    }

    fn preview(&mut self) {
        let version = self.driver.version();
        self.key("secondary-shift-e");
        assert!(
            word(self.layout(), "detail").contains("scrolling"),
            "{:?}",
            self.layout()
        );
        self.key("secondary-shift-r");
        assert_eq!(self.layout().get("preview"), Some(&true.into()));
        assert_eq!(self.layout().get("height"), Some(&28_i64.into()));
        assert_eq!(self.driver.version(), version);
    }

    fn approve(&mut self, verified: &str) {
        self.key("secondary-shift-y");
        assert!(word(self.layout(), "detail").starts_with("Checking"));
        self.driver.observe(&self.desk.ws);
        self.draw();
        assert!(word(self.layout(), "title").starts_with(verified));
    }
}

#[test]
fn review_cabinet_while_typing_and_seeking() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut room = Room::new(&data);
    let desk = &mut room.desk;
    desk.select("Pacific.wav");
    desk.send(Data::map([("action", "play".into())]));
    desk.sound("playing");
    let closed = desk.detach();
    desk.key("controls", "p", true);
    desk.sound("paused");
    desk.pump(|d| word(d.controls().get("sound").unwrap(), "state") == "paused");
    let mount = desk.controls();
    let selected = desk.select("Breakwater.wav");
    let type_note = |s: &str| Data::map([("typed", true.into()), ("value", s.into())]);
    desk.send(type_note("Pacific\n\nBring up the guitar."));
    desk.until(|s| word(s.get("note").unwrap(), "state") == "dirty");
    let generation = desk.ws.desktop_generation(SHELL).unwrap();
    room.key("secondary-shift-e");
    #[cfg(feature = "capture")]
    capture(&room, &data);
    room.key("secondary-shift-r");
    let original = room.serial();
    room.key("secondary-shift-n");
    assert_eq!(room.layout().get("height"), Some(&40_i64.into()));
    assert_eq!(room.driver.version(), 0);
    room.preview();
    room.desk.send(Data::map([("find", "open".into())]));
    room.desk.until(|state| {
        state
            .get("finder")
            .is_some_and(|f| f.get("pending").is_none())
    });
    room.desk.send(Data::map([("action", "play".into())]));
    room.desk.send(Data::map([("control", "toggle".into())]));
    let covered = room.serial();
    room.driver.old_click(&room.desk.ws, covered);
    assert!(room.updates.try_recv().is_err());
    room.desk.send(Data::map([("find", "close".into())]));
    assert_eq!(room.layout().get("preview"), Some(&true.into()));
    assert_eq!(room.driver.version(), 0);
    assert_eq!(room.desk.controls(), mount);
    room.driver.old_click(&room.desk.ws, original);
    assert!(room.updates.try_recv().is_err());
    #[cfg(feature = "capture")]
    capture(&room, &data);
    let approved = room.serial();
    room.approve("Compact verified");
    assert_eq!(room.driver.version(), 1);
    assert_eq!(room.desk.controls(), mount);
    assert_eq!(
        word(&room.desk.state(), "text"),
        "Pacific\n\nBring up the guitar."
    );
    let position = mount
        .get("sound")
        .unwrap()
        .get("position")
        .unwrap()
        .as_i64()
        .unwrap()
        + 120000;
    room.desk.key("controls", "right", false);
    room.desk.pump(|d| {
        [d.state(), d.controls()]
            .iter()
            .all(|s| s.get("sound").unwrap().get("position") == Some(&position.into()))
    });
    let text = "Pacific\n\nBring up the guitar.\n0:05   Keep the echo.";
    room.desk.send(type_note(text));
    let after_seek = room.desk.controls();
    room.key("secondary-shift-r");
    assert_eq!(room.layout().get("height"), Some(&40_i64.into()));
    assert_eq!(room.driver.version(), 1);
    room.key("secondary-shift-n");
    assert_eq!(room.layout().get("height"), Some(&28_i64.into()));
    room.key("secondary-shift-r");
    room.approve("Undo verified");
    assert_eq!(room.driver.version(), 2);
    assert_eq!(room.layout().get("height"), Some(&40_i64.into()));
    assert_eq!(room.desk.ws.desktop_generation(SHELL), Some(generation));
    assert_eq!(room.desk.controls(), after_seek);
    assert_eq!(word(&room.desk.state(), "selected"), selected);
    assert_eq!(word(&room.desk.state(), "text"), text);
    assert_eq!(
        room.desk.state().get("sound").unwrap().get("position"),
        Some(&position.into())
    );
    room.preview();
    room.driver.old_click(&room.desk.ws, approved);
    assert!(room.updates.try_recv().is_err());
    room.key("secondary-shift-n");
    room.desk.key(SHELL, "d", true);
    room.desk.closed(closed);
    room.desk.send(Data::map([("control", "stop".into())]));
    room.desk.sound("cancelled");
    room.desk.notes.tick(&room.desk.editor);
    drop(room);
    let fresh = Room::new(&data);
    assert_eq!(word(&fresh.desk.state(), "text"), text);
    assert_eq!(fresh.driver.version(), 0);
}

#[test]
fn messages_cannot_approve_and_reload_expires_the_decision() {
    let dir = tempfile::tempdir().unwrap();
    let mut room = Room::new(&dir.path().canonicalize().unwrap());
    assert!(!room.driver.press(&room.desk.ws, "secondary-shift-y"));
    room.preview();
    assert!(!room.driver.press(&room.desk.ws, "y"));
    for sender in ["stranger", "controls", SHELL] {
        let forged = Data::map([
            ("action", "apply".into()),
            ("serial", room.serial().to_string().into()),
            ("height", 12_i64.into()),
            ("path", "../main.luau".into()),
            ("url", "https://example.invalid".into()),
        ]);
        room.driver.output.receive(&room.ui, sender, forged.clone());
        room.desk.ws.send(sender, SHELL, forged);
    }
    assert!(room.updates.try_recv().is_err());
    assert_eq!(room.driver.version(), 0);
    room.desk.ws.reload();
    room.key("secondary-shift-y");
    assert_eq!(room.driver.version(), 0);
    assert_eq!(room.layout().get("height"), Some(&40_i64.into()));
    assert!(word(room.layout(), "detail").contains("changed"));
}

#[cfg(feature = "capture")]
fn capture(room: &Room, data: &Path) {
    use moonframe_core::entries::{CheckOptions, RootPolicy};
    let Some(out) = env::var_os("REVIEW_SHOT") else {
        return;
    };
    let root = data.join("apps/desktop-workbench");
    let preview = room.layout().get("preview") == Some(&true.into());
    let entry = data.join(if preview {
        "review"
    } else {
        "explain"
    });
    fs::create_dir(&entry).unwrap();
    // render_entry cannot register a host view. Omit only the native
    // strip and shell metadata. Supply the same read-only provider
    // snapshot via the entry's own key under the capture sandbox.
    let source = fs::read_to_string(root.join("main.luau"))
        .unwrap()
        .replace(
            "local state: State = {",
            "if previous then return previous end\n local state: State = {",
        )
        .replace("app.room_layout", "app[\"check:entry\"]");
    fs::write(
        entry.join("main.luau"),
        source
            .lines()
            .filter(|line| {
                !line.starts_with("\tabout =")
                    && !line.starts_with("\twindow =")
                    && !line.contains("ui.view {")
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let options = CheckOptions {
        roots: Some(root.clone().into()),
        state: vec![room.desk.state()],
        app: vec![Data::map([("check:entry", room.layout().clone())])],
        ..Default::default()
    };
    // A 720p Mac desktop leaves roughly 656 points of content after
    // the menu and title bars. Keep the native strip's actual allocation.
    for size in [(1040., 656.), (1280., 720.)] {
        let image =
            moonframe::render_entry(&entry, &RootPolicy::default(), &options, size).unwrap();
        let snapshot = image.snapshot.unwrap();
        assert_eq!(snapshot.error, None);
        assert!(snapshot.diagnostics.is_empty());
        assert!(format!("{:?}", snapshot.tree).contains(word(room.layout(), "title")));
        assert_eq!(
            snapshot.state.unwrap().get("text"),
            room.desk.state().get("text")
        );

        let bounds = |suffix: &str| {
            image
                .bounds
                .iter()
                .find(|b| b.path.ends_with(suffix))
                .unwrap()
        };
        let list = bounds("/#cabinet-list");
        for file in ["Breakwater.wav", "Pacific.wav", "Read me.txt"] {
            let key = row(&room.desk.state(), "files", file, "key");
            let item = bounds(&format!("/#cabinet-list/#{key}"));
            assert_eq!(
                item.height,
                if preview {
                    28.
                } else {
                    40.
                }
            );
            assert!(
                item.y >= list.y && item.y + item.height <= list.y + list.height,
                "{file} clipped"
            );
        }
        let player = bounds("@check:entry/1/0/1");
        let draft = bounds("@check:entry/1/1/1/1");
        let shelf = bounds("@check:entry/2");
        assert!(player.height >= 168. && draft.height >= 180.);
        assert!(player.x + player.width <= draft.x);
        for panel in [player, draft] {
            assert!(panel.y + panel.height <= shelf.y && panel.x + panel.width <= size.0);
        }
        if preview && size.0 == 1040. {
            fs::write(&out, image.png).unwrap();
        }
    }
}

#[test]
fn missing_live_rows_block_approval_and_verification() {
    let dir = tempfile::tempdir().unwrap();
    let mut room = Room::new(&dir.path().canonicalize().unwrap());
    let rows = room.desk.state().get("files").unwrap().clone();
    let list = |files| {
        Data::map([(
            "cabinet",
            Data::map([("files", files), ("total", 0_i64.into())]),
        )])
    };
    room.preview();
    room.desk.send(list(Data::List(vec![])));
    room.key("secondary-shift-y");
    assert_eq!(room.driver.version(), 0);
    room.desk.send(list(rows.clone()));
    room.preview();
    room.key("secondary-shift-y");
    room.desk.send(list(Data::List(vec![])));
    room.driver.observe(&room.desk.ws);
    room.draw();
    assert!(word(room.layout(), "detail").contains("Couldn’t verify"));
    assert_eq!(room.driver.version(), 1);
    room.desk.send(list(rows));
    room.key("secondary-shift-r");
    room.approve("Undo verified");
}
