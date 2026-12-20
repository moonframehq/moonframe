use {
    super::*,
    moonframe_core::{Input, Node, Pressed},
    moonframe_desktop::ShelfItemId,
};

fn field<'a>(node: &'a Node, id: &str) -> Option<&'a Input> {
    match node {
        Node::Input(input) if input.id.as_deref() == Some(id) => Some(input),
        Node::Stack(stack) => stack.children.iter().find_map(|child| field(child, id)),
        Node::Overlay(overlay) => field(&overlay.content, id),
        _ => None,
    }
}

fn results(state: &Data) -> &[Data] {
    match state.get("finder").and_then(|f| f.get("rows")) {
        Some(Data::List(rows)) => rows,
        _ => &[],
    }
}

fn ready(state: &Data) -> bool {
    state
        .get("finder")
        .is_some_and(|f| f.get("pending").is_none())
}

impl Desk {
    fn input(&self, id: &str) -> &Input {
        field(self.ws.slot(SHELL).unwrap().view().unwrap(), id).unwrap()
    }

    fn open_search(&mut self) {
        let keys = self.ws.slot(SHELL).unwrap().keys().unwrap();
        let shortcut = |mac| Pressed {
            key: "f",
            text: None,
            shift: false,
            cmd: mac,
            ctrl: !mac,
            alt: false,
        };
        let open = keys.message(None, &shortcut(true), true, false).unwrap();
        assert_eq!(
            Some(open),
            keys.message(None, &shortcut(false), false, false)
        );
        self.send(open.clone());
        self.until(ready);
        assert!(self.input("room-search").focus);
    }

    fn type_search(&mut self, text: &str) {
        let msg = self.input("room-search").change.as_ref().unwrap();
        self.send(Input::message(msg, text));
    }

    fn search_key(&mut self, key: &str) {
        let Node::Stack(root) = self.ws.slot(SHELL).unwrap().view().unwrap() else {
            panic!()
        };
        let Some(Node::Overlay(panel)) = root.children.last() else {
            panic!()
        };
        assert!(panel.open && panel.backdrop);
        assert_eq!(panel.place, moonframe_core::Placement::Top);
        assert_eq!(panel.look.style.margin.top, Some(76.));
        let stroke = Pressed {
            key,
            text: None,
            shift: false,
            cmd: false,
            ctrl: false,
            alt: false,
        };
        let msg = panel
            .keys
            .message(panel.dismiss.as_ref(), &stroke, true, true)
            .unwrap();
        self.send(msg.clone());
    }
}

#[test]
fn keyboard_finds_real_targets_without_starting_a_preview() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    let key = desk.select("Pacific.wav");
    desk.send(Data::map([("action", "stage".into())]));
    desk.until(|s| !word(s, "pinned").is_empty());
    desk.select("Breakwater.wav");
    desk.open_search();
    let state = desk.state();
    let page = results(&state);
    for kind in ["file", "shelf", "app", "command"] {
        assert!(page.iter().any(|row| word(row, "kind") == kind), "{page:?}");
    }
    assert!(!format!("{page:?}").contains(data.to_str().unwrap()));
    desk.type_search("break");
    desk.type_search("PACIFIC");
    desk.until(ready);
    let state = desk.state();
    assert!(
        results(&state)
            .iter()
            .all(|r| word(r, "label") == "Pacific.wav")
    );
    assert_eq!(word(&results(&state)[0], "kind"), "shelf");
    desk.search_key("down");
    desk.search_key("enter");
    desk.until(|s| s.get("finder").is_none());
    assert_eq!(word(&desk.state(), "selected"), key);
    for (text, kind) in [("Player", "app"), ("Play with", "command")] {
        desk.open_search();
        desk.type_search(text);
        desk.until(ready);
        desk.search_key("enter");
        desk.until(|s| s.get("finder").is_none());
        assert_eq!(word(&desk.state(), "reveal"), kind);
        assert!(desk.state().get("sound").unwrap().get("op").is_none());
    }
    assert!(!desk.provider.needs_tick());
}

#[test]
fn search_refreshes_on_revoke_remove_and_cabinet_delete() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    for name in ["Pacific.wav", "Breakwater.wav"] {
        desk.select(name);
        desk.send(Data::map([("action", "stage".into())]));
        desk.until(|s| !row(s, "shelf", name, "id").is_empty());
    }
    let id = |name| ShelfItemId::new(row(&desk.state(), "shelf", name, "id")).unwrap();
    let pacific = id("Pacific.wav");
    let other = id("Breakwater.wav");
    desk.send(Data::map([("pin", other.as_str().into())]));
    desk.open_search();
    desk.type_search("Pacific");
    desk.until(ready);
    let page = desk.state();
    let shelf = results(&page)
        .iter()
        .find(|r| word(r, "kind") == "shelf")
        .unwrap();
    desk.send(Data::map([
        ("find", "choose".into()),
        ("token", word(shelf, "token").into()),
    ]));
    desk.until(|s| s.get("finder").is_none());
    assert_eq!(word(&desk.state(), "pinned"), pacific.as_str());
    desk.open_search();
    desk.type_search("shared shelf");
    desk.until(ready);
    let before = desk.state();
    let old = results(&before)
        .iter()
        .find(|r| word(r, "label") == "Breakwater.wav")
        .unwrap();
    // Revoke after rendering, before delivering the invalidation.
    let start = desk.history.len();
    desk.provider.shelf().unwrap().revoke(&other).unwrap();
    desk.send(Data::map([
        ("find", "choose".into()),
        ("token", word(old, "token").into()),
    ]));
    desk.until(|s| {
        ready(s)
            && !results(s).is_empty()
            && results(s).iter().all(|r| word(r, "label") == "Pacific.wav")
    });
    assert_eq!(word(&desk.state(), "pinned"), pacific.as_str());
    assert!(!desk.history[start..].iter().any(|msg| {
        msg.get("destination")
            .is_some_and(|d| d.get("kind").is_some())
    }));
    desk.provider.shelf().unwrap().remove(&pacific).unwrap();
    desk.until(|s| ready(s) && results(s).is_empty());
    desk.type_search("Pacific");
    desk.until(|s| ready(s) && !results(s).is_empty());
    fs::remove_file(data.join("Recordings/Pacific.wav")).unwrap();
    desk.until(|s| ready(s) && results(s).is_empty());
    desk.search_key("enter");
    assert!(ready(&desk.state()));
    desk.search_key("escape");
    assert!(desk.state().get("finder").is_none());
}

#[test]
fn dismiss_restores_the_editor_and_ignores_late_results() {
    let dir = tempfile::tempdir().unwrap();
    let mut desk = Desk::new(&dir.path().canonicalize().unwrap());
    let draft = "Listen for the last chord";
    desk.send(Input::message(
        desk.input("note").change.as_ref().unwrap(),
        draft,
    ));
    desk.until(|s| word(s.get("note").unwrap(), "state") == "dirty");
    let (_, open) = desk
        .input("note")
        .keys
        .iter()
        .find(|(key, _)| key.secondary && key.key == "f")
        .unwrap();
    desk.send(Input::message(open, draft));
    assert!(desk.input("room-search").focus);
    desk.type_search("Pacific");
    desk.search_key("escape");
    assert!(desk.input("note").focus);
    desk.open_search();
    desk.type_search("absent");
    desk.until(ready);
    assert!(results(&desk.state()).is_empty());
    assert_eq!(word(&desk.state(), "text"), draft);
    assert_eq!(word(desk.state().get("note").unwrap(), "state"), "dirty");
}

#[test]
#[cfg(feature = "capture")]
#[ignore = "requires a headless GPU renderer"]
fn search_field_stays_put_as_the_page_shrinks() {
    use moonframe_core::entries::{CheckOptions, RootPolicy};
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let mut desk = Desk::new(&data);
    desk.select("Pacific.wav");
    desk.send(Data::map([("action", "stage".into())]));
    desk.until(|s| !word(s, "pinned").is_empty());
    desk.open_search();
    let broad = desk.state();
    desk.type_search("pac");
    let pending = desk.state();
    desk.until(ready);
    let narrow = desk.state();
    assert!(results(&broad).len() > results(&narrow).len());
    desk.type_search("absent");
    desk.until(ready);
    let empty = desk.state();
    assert!(results(&empty).is_empty());
    for i in 0..10 {
        fs::write(data.join(format!("Recordings/Track {i}.txt")), []).unwrap();
    }
    desk.type_search("Track");
    desk.until(|s| ready(s) && results(s).len() > 7);
    let overflowing = desk.state();

    // The headless entry provides its own shell. Replay real worker pages
    // without installing the native review strip or opening a host window.
    let root = data.join("apps/desktop-workbench");
    let entry = data.join("search");
    fs::create_dir(&entry).unwrap();
    let source = fs::read_to_string(root.join("main.luau")).unwrap().replace(
        "local state: State = {",
        "if previous then return previous end\n local state: State = {",
    );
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
    let mut first = None;
    for size in [(1040., 656.), (1440., 1000.)] {
        for state in [&broad, &pending, &narrow, &empty, &overflowing] {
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
            let bounds = |suffix: &str| {
                image
                    .bounds
                    .iter()
                    .find(|b| b.path.ends_with(suffix))
                    .unwrap_or_else(|| panic!("missing {suffix}: {:?}", image.bounds))
            };
            let header = bounds("/#search-header");
            let input = bounds("/#search-header/1");
            let footer = bounds("/#search-footer");
            assert!(footer.y + footer.height <= size.1);
            assert!(header.y >= 76. && header.y < 80.);
            assert_eq!(header.height, 64.);
            assert_eq!(input.y, *first.get_or_insert(input.y));
            if results(state).len() > 7 {
                assert_eq!(bounds("/#results").height, 7. * 46.);
            }
            println!(
                "{size:?} hits={} field={} bottom={}",
                results(state).len(),
                input.y,
                footer.y + footer.height
            );
        }
    }
}

#[test]
#[ignore = "headless provider round trip and real Luau view"]
fn search_round_trip_bench() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let folder = fixture(&data).unwrap();
    for i in 0..120 {
        fs::write(folder.join(format!("Track {i:03}.txt")), []).unwrap();
    }
    let mut desk = Desk::new(&data);
    desk.open_search();
    let mut times = Vec::new();
    for _ in 0..100 {
        for text in ["Track", "Track 11", "Player", "absent"] {
            let start = Instant::now();
            desk.type_search(text);
            desk.until(ready);
            times.push(start.elapsed());
        }
    }
    times.sort_unstable();
    for percentile in [50, 95, 99] {
        println!(
            "Search p{percentile} {:?}",
            times[times.len() * percentile / 100]
        );
    }
}
