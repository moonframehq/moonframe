use {
    super::{
        BACKLOG, Browser, Browsers, Control, Data, Event, folder, press_hits_page,
        room::{CREATE_WINDOW, CREATES_PER_MOD, CREATES_TOTAL, PER_MOD, Retry, TOTAL},
        shows,
    },
    gpui_kit::{Bounds, point, px, size},
    moonframe_core::Look,
    std::{
        collections::BTreeMap,
        path::PathBuf,
        rc::Rc,
        sync::Arc,
        time::{Duration, Instant},
    },
};

pub(super) fn element(id: &str, url: Option<&str>) -> Browser {
    Browser {
        look: Look::default(),
        id: id.to_owned(),
        url: url.map(str::to_owned),
        resume_url: None,
        zoom: 1.0,
        navigate: Some(Data::Map(BTreeMap::from([(
            "go".to_owned(),
            Data::Bool(true),
        )]))),
        loading: Some(Data::String("loading".to_owned())),
        folder: None,
        storage: None,
        profile: None,
        popups: Vec::new(),
        block: None,
        blocking: true,
    }
}

fn browsers() -> Browsers {
    Browsers::new(Arc::new(|| {}))
}

#[test]
fn pages_are_kept_by_mod_and_id_and_bounded() {
    let mut browsers = browsers();
    let first = browsers.open("docs", &element("a", None)).unwrap();
    let again = browsers.open("docs", &element("a", None)).unwrap();
    assert!(Rc::ptr_eq(&first, &again));
    assert!(!Rc::ptr_eq(
        &first,
        &browsers.open("other", &element("a", None)).unwrap()
    ));
    for id in ["b", "c", "d"] {
        browsers.open("docs", &element(id, None)).unwrap();
    }
    let refused = browsers.open("docs", &element("e", None));
    assert!(refused.is_err_and(|error| error.contains("already has")));
}

#[test]
fn another_profile_is_another_page() {
    let mut browsers = browsers();
    let shared = browsers.open("docs", &element("a", None)).unwrap();
    let mut own = element("a", None);
    own.profile = Some("agent".to_owned());
    let apart = browsers.open("docs", &own).unwrap();
    assert!(!Rc::ptr_eq(&shared, &apart));
    assert!(Rc::ptr_eq(&apart, &browsers.open("docs", &own).unwrap()));
    assert!(!Rc::ptr_eq(
        &apart,
        &browsers.open("docs", &element("a", None)).unwrap()
    ));
}

#[test]
fn a_page_no_element_shows_gives_its_place_to_a_new_one() {
    let mut browsers = browsers();
    // Four panes, drawn once; then three of them close and the window
    // draws twice more with only `a`.
    for id in ["a", "b", "c", "d"] {
        browsers.open("docs", &element(id, None)).unwrap();
    }
    browsers.pages();
    let shown = browsers.open("docs", &element("a", None)).unwrap();
    browsers.pages();
    browsers.open("docs", &element("a", None)).unwrap();
    browsers.pages();
    // New panes open in the closed ones' place, as often as asked.
    for id in ["e", "f", "g", "h", "i"] {
        browsers.open("docs", &element("a", None)).unwrap();
        browsers.open("docs", &element(id, None)).unwrap();
        browsers.pages();
        browsers.open("docs", &element("a", None)).unwrap();
        browsers.pages();
    }
    assert_eq!(browsers.pages().0.len(), 4);
    assert!(Rc::ptr_eq(
        &shown,
        &browsers.open("docs", &element("a", None)).unwrap()
    ));
    // Four on screen at once still leave no room for a fifth, whichever
    // comes first in the tree.
    for id in ["i", "j", "k"] {
        browsers.open("docs", &element(id, None)).unwrap();
    }
    browsers.pages();
    let refused = browsers.open("docs", &element("z", None));
    assert!(refused.is_err_and(|error| error.contains("already has")));
}

#[test]
fn replacing_a_shown_page_schedules_one_retry_and_five_shown_do_not() {
    let mut browsers = browsers();
    for id in ["a", "b", "c", "d"] {
        browsers.open("docs", &element(id, None)).unwrap();
    }
    let (_, retry) = browsers.pages();
    assert_eq!(retry, Retry::None);
    // Replace `d` with `e` on the very next draw (with `e` drawn first):
    // frame 1 refuses because `d` was drawn on frame 0, then schedules a retry.
    assert!(browsers.open("docs", &element("e", None)).is_err());
    for id in ["a", "b", "c"] {
        browsers.open("docs", &element(id, None)).unwrap();
    }
    let (_, retry) = browsers.pages();
    assert_eq!(retry, Retry::NextFrame);
    // Frame 2: `d` is now idle, so `e` takes its slot and no further retry is needed.
    browsers.open("docs", &element("e", None)).unwrap();
    for id in ["a", "b", "c"] {
        browsers.open("docs", &element(id, None)).unwrap();
    }
    let (pages, retry) = browsers.pages();
    assert_eq!(pages.len(), PER_MOD);
    assert_eq!(retry, Retry::None);
    // Drawing a fifth page alongside all four shown ones still refuses and
    // must not schedule another draw.
    assert!(browsers.open("docs", &element("z", None)).is_err());
    for id in ["a", "b", "c", "e"] {
        browsers.open("docs", &element(id, None)).unwrap();
    }
    let (_, retry) = browsers.pages();
    assert_eq!(retry, Retry::None);
}

#[test]
fn replacing_a_page_at_the_app_wide_limit_schedules_one_retry() {
    let mut browsers = browsers();
    let mods = ["m0", "m1", "m2", "m3"];
    for owner in mods {
        for n in 0..PER_MOD {
            browsers
                .open(owner, &element(&n.to_string(), None))
                .unwrap();
        }
    }
    let (pages, retry) = browsers.pages();
    assert_eq!(pages.len(), TOTAL);
    assert_eq!(retry, Retry::None);
    // `m4` asks for a page while `m3` drops one of its four on the same draw.
    assert!(browsers.open("m4", &element("a", None)).is_err());
    for owner in ["m0", "m1", "m2"] {
        for n in 0..PER_MOD {
            browsers
                .open(owner, &element(&n.to_string(), None))
                .unwrap();
        }
    }
    for n in 0..(PER_MOD - 1) {
        browsers.open("m3", &element(&n.to_string(), None)).unwrap();
    }
    let (_, retry) = browsers.pages();
    assert_eq!(retry, Retry::NextFrame);
    // Next frame evicts `m3`'s dropped page and settles with no more retries.
    browsers.open("m4", &element("a", None)).unwrap();
    for owner in ["m0", "m1", "m2"] {
        for n in 0..PER_MOD {
            browsers
                .open(owner, &element(&n.to_string(), None))
                .unwrap();
        }
    }
    for n in 0..(PER_MOD - 1) {
        browsers.open("m3", &element(&n.to_string(), None)).unwrap();
    }
    let (pages, retry) = browsers.pages();
    assert_eq!(pages.len(), TOTAL);
    assert_eq!(retry, Retry::None);
    // With all 16 still drawn, another mod's request refuses without retrying.
    assert!(browsers.open("m5", &element("a", None)).is_err());
    browsers.open("m4", &element("a", None)).unwrap();
    for owner in ["m0", "m1", "m2"] {
        for n in 0..PER_MOD {
            browsers
                .open(owner, &element(&n.to_string(), None))
                .unwrap();
        }
    }
    for n in 0..(PER_MOD - 1) {
        browsers.open("m3", &element(&n.to_string(), None)).unwrap();
    }
    let (_, retry) = browsers.pages();
    assert_eq!(retry, Retry::None);
}

#[test]
fn evicting_and_reopening_a_folder_app_keeps_unsaved_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut browsers = browsers().keeping_storage(Some(dir.path().to_path_buf()));
    let app = |id: &str| Browser {
        folder: Some(PathBuf::from("/tmp/acme")),
        storage: Some("board".to_owned()),
        ..element(id, None)
    };
    let page = browsers.open("notes", &app("board")).unwrap();
    for id in ["b", "c", "d"] {
        browsers.open("notes", &element(id, None)).unwrap();
    }
    browsers.pages();
    // Persist an initial value, then queue a newer unsaved change right before
    // `board` goes off-screen and is evicted.
    page.folder
        .as_ref()
        .unwrap()
        .keeper
        .report(r#"{"storage":{"draft":"v1"}}"#.to_owned());
    browsers.flush();
    page.folder
        .as_ref()
        .unwrap()
        .keeper
        .report(r#"{"storage":{"draft":"v2"}}"#.to_owned());
    drop(page);
    // Only `c` and `d` stay on screen for frame 1, so both `board` and `b` go idle.
    browsers.open("notes", &element("c", None)).unwrap();
    browsers.open("notes", &element("d", None)).unwrap();
    browsers.pages();
    // Evict `board` and `b`, then immediately reopen the same folder storage.
    browsers.open("notes", &element("e", None)).unwrap();
    browsers.open("notes", &element("f", None)).unwrap();
    browsers.pages();
    browsers.open("notes", &element("e", None)).unwrap();
    browsers.open("notes", &element("f", None)).unwrap();
    browsers.pages();
    let reopened = browsers.open("notes", &app("board")).unwrap();
    assert_eq!(
        reopened
            .folder
            .as_ref()
            .unwrap()
            .keeper
            .current()
            .get("draft")
            .map(String::as_str),
        Some("v2")
    );
    browsers.flush();
    let file = folder::storage::storage_file(dir.path(), "notes", "board");
    assert_eq!(
        folder::storage::load(&file)
            .get("draft")
            .map(String::as_str),
        Some("v2")
    );
}

#[test]
fn page_creation_is_rate_limited_per_mod_and_app_wide() {
    let mut browsers = browsers();
    let mut now = Instant::now();
    browsers.room.set_now(now);
    // Eviction churn: a mod cycling ids cannot exceed CREATES_PER_MOD in CREATE_WINDOW.
    let mut created = 0;
    while created < CREATES_PER_MOD {
        for _ in 0..PER_MOD {
            if created == CREATES_PER_MOD {
                break;
            }
            browsers
                .open("churn", &element(&format!("p{created}"), None))
                .unwrap();
            created += 1;
        }
        // Advance two draws with nothing shown so the previous batch goes idle.
        browsers.pages();
        browsers.pages();
    }
    let refused = browsers.open("churn", &element("overflow", None));
    assert!(refused.is_err_and(|error| error.contains("too many pages")));
    // Rate-limited refusals must not evict idle pages or spin next-frame
    // retries, and instead schedule one wake when the rate window expires.
    let (pages, retry) = browsers.pages();
    assert_eq!(pages.len(), PER_MOD);
    assert_eq!(retry, Retry::At(now + CREATE_WINDOW));
    // Existing pages of the mod still update cleanly while rate-limited,
    // clearing any scheduled wake once nothing is refused.
    let kept_id = format!("p{}", CREATES_PER_MOD - 1);
    browsers.open("churn", &element(&kept_id, None)).unwrap();
    let (_, retry) = browsers.pages();
    assert_eq!(retry, Retry::None);
    // Storage-key mismatch churn on one id hits the same per-mod cap without
    // closing the current page once refused, and schedules one wake.
    let flipper_start = now + Duration::from_secs(2);
    browsers.room.set_now(flipper_start);
    let toggle = |key: &str| Browser {
        folder: Some(PathBuf::from("/tmp/acme")),
        storage: Some(key.to_owned()),
        ..element("flip", None)
    };
    let mut last = None;
    for step in 0..CREATES_PER_MOD {
        let key = if step.is_multiple_of(2) {
            "a"
        } else {
            "b"
        };
        last = Some(browsers.open("flipper", &toggle(key)).unwrap());
    }
    let last = last.unwrap();
    let next_key = if CREATES_PER_MOD.is_multiple_of(2) {
        "a"
    } else {
        "b"
    };
    let prev_key = if CREATES_PER_MOD.is_multiple_of(2) {
        "b"
    } else {
        "a"
    };
    let refused = browsers.open("flipper", &toggle(next_key));
    assert!(refused.is_err_and(|error| error.contains("too many pages")));
    assert!(Rc::ptr_eq(
        &last,
        &browsers.open("flipper", &toggle(prev_key)).unwrap()
    ));
    let (_, retry) = browsers.pages();
    assert_eq!(retry, Retry::At(flipper_start + CREATE_WINDOW));
    // App-wide limit: two mods above already reached CREATES_TOTAL (2 * 12 = 24),
    // and the oldest creation in the app-wide queue is at `now`.
    assert_eq!(CREATES_PER_MOD * 2, CREATES_TOTAL);
    let refused = browsers.open("fresh", &element("x", None));
    assert!(refused.is_err_and(|error| error.contains("too many pages")));
    let (_, retry) = browsers.pages();
    assert_eq!(retry, Retry::At(now + CREATE_WINDOW));
    // After CREATE_WINDOW elapses from `flipper_start`, all budgets recover.
    now = flipper_start + CREATE_WINDOW;
    browsers.room.set_now(now);
    browsers.open("churn", &element("recovered", None)).unwrap();
    browsers.open("flipper", &toggle(next_key)).unwrap();
    browsers.open("fresh", &element("x", None)).unwrap();
    let (_, retry) = browsers.pages();
    assert_eq!(retry, Retry::None);
}

#[test]
fn a_new_url_from_the_mod_navigates_and_the_same_one_does_not() {
    let mut browsers = browsers();
    let page = browsers
        .open("docs", &element("a", Some("https://a.test/")))
        .unwrap();
    // Not built yet: the first address waits for the view.
    assert_eq!(
        page.state.borrow().pending.as_deref(),
        Some("https://a.test/")
    );
    page.state.borrow_mut().pending = None;
    browsers
        .open("docs", &element("a", Some("https://a.test/")))
        .unwrap();
    assert_eq!(page.state.borrow().pending, None);
    browsers
        .open("docs", &element("a", Some("https://b.test/")))
        .unwrap();
    assert_eq!(
        page.state.borrow().pending.as_deref(),
        Some("https://b.test/")
    );
}

#[test]
fn reports_become_the_messages_the_mod_asked_for() {
    let mut browsers = browsers();
    let page = browsers.open("docs", &element("a", None)).unwrap();
    let started = page.report(Event::Started("https://a.test/".to_owned()));
    let field = |msg: &Data, key: &str| match msg {
        Data::Map(map) => map.get(key).cloned(),
        _ => None,
    };
    assert_eq!(started.len(), 2);
    // A string message is wrapped; a table one gets the fields added.
    assert_eq!(
        field(&started[0], "msg"),
        Some(Data::String("loading".to_owned()))
    );
    assert_eq!(field(&started[0], "loading"), Some(Data::Bool(true)));
    assert_eq!(field(&started[1], "go"), Some(Data::Bool(true)));
    assert_eq!(
        field(&started[1], "url"),
        Some(Data::String("https://a.test/".to_owned()))
    );
    assert_eq!(field(&started[1], "loading"), Some(Data::Bool(true)));
    // The load ending is news; the same report again is not.
    let finished = page.report(Event::Finished("https://a.test/".to_owned()));
    assert_eq!(finished.len(), 2);
    assert_eq!(field(&finished[1], "loading"), Some(Data::Bool(false)));
    assert_eq!(
        page.report(Event::Finished("https://a.test/".to_owned()))
            .len(),
        1
    );
    let titled = page.report(Event::Title("A".to_owned()));
    assert_eq!(
        field(&titled[0], "title"),
        Some(Data::String("A".to_owned()))
    );
    // A popup's address opens in the page; anything else is ignored.
    assert!(page.report(Event::Open("vscode://x".to_owned())).is_empty());
    assert_eq!(page.state.borrow().pending, None);
    // Nor a file, which a web page must not reach.
    assert!(
        page.report(Event::Open("file:///etc/passwd".to_owned()))
            .is_empty()
    );
    assert_eq!(page.state.borrow().pending, None);
    page.report(Event::Open("https://c.test/".to_owned()));
    assert_eq!(
        page.state.borrow().pending.as_deref(),
        Some("https://c.test/")
    );
}

#[test]
fn typed_addresses_load_even_the_one_shown() {
    let mut browsers = browsers();
    let page = browsers
        .open("docs", &element("a", Some("https://a.test/")))
        .unwrap();
    page.state.borrow_mut().pending = None;
    assert!(browsers.visit("docs", "a", "a.test/"));
    assert_eq!(
        page.state.borrow().pending.as_deref(),
        Some("https://a.test/")
    );
    assert!(browsers.visit("docs", "a", "two words"));
    assert_eq!(
        page.state.borrow().pending.as_deref(),
        Some("https://duckduckgo.com/?q=two+words")
    );
    assert!(!browsers.visit("docs", "a", "  "));
    assert!(!browsers.visit("docs", "b", "a.test"));
    // The mod's address still stands: a new render does not undo it.
    assert_eq!(page.address().as_deref(), Some("https://a.test/"));
}

#[test]
fn a_folder_app_starts_on_its_index_and_another_storage_is_another_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut browsers = browsers().keeping_storage(Some(dir.path().to_path_buf()));
    let app = |id: &str, storage: Option<&str>| Browser {
        folder: Some(PathBuf::from("/tmp/acme")),
        storage: storage.map(str::to_owned),
        ..element(id, None)
    };
    let page = browsers
        .open("notes", &app("board", Some("board")))
        .unwrap();
    assert_eq!(
        page.state.borrow().pending.as_deref(),
        Some(folder::start().as_str())
    );
    let same = browsers
        .open("notes", &app("board", Some("board")))
        .unwrap();
    assert!(Rc::ptr_eq(&page, &same));
    // Two browser IDs with the same owner and storage key share one keeper.
    let twin = browsers
        .open("notes", &app("board-2", Some("board")))
        .unwrap();
    assert!(!Rc::ptr_eq(&page, &twin));
    assert!(Arc::ptr_eq(
        &page.folder.as_ref().unwrap().keeper,
        &twin.folder.as_ref().unwrap().keeper
    ));
    page.folder
        .as_ref()
        .unwrap()
        .keeper
        .report(r#"{"storage":{"shared":"yes"}}"#.to_owned());
    assert_eq!(
        twin.folder
            .as_ref()
            .unwrap()
            .keeper
            .current()
            .get("shared")
            .map(String::as_str),
        Some("yes")
    );
    // Replacing a folder page and flushing saves all pending storage to disk.
    let other = browsers.open("notes", &app("board", None)).unwrap();
    assert!(!Rc::ptr_eq(&page, &other));
    browsers.flush();
    let file = folder::storage::storage_file(dir.path(), "notes", "board");
    assert_eq!(
        folder::storage::load(&file)
            .get("shared")
            .map(String::as_str),
        Some("yes")
    );
    // A runtime sandbox failure marks the page failed and clears its view.
    assert!(other.control(Control::Failed("origin was not opaque".to_owned())));
    assert_eq!(other.failed().as_deref(), Some("origin was not opaque"));
    let web = browsers
        .open("notes", &element("board", Some("https://a.test/")))
        .unwrap();
    assert!(web.folder.is_none());
    // A folder app's address is the host's own, never the system's.
    assert_eq!(other.command(moonframe_core::BrowserCommand::Open), None);
}

#[test]
fn control_events_survive_report_backlog_and_ignore_replaced_views() {
    let mut browsers = browsers();
    let noisy = browsers.open("docs", &element("noisy", None)).unwrap();
    let app = |storage: Option<&str>| Browser {
        folder: Some(PathBuf::from("/tmp/acme")),
        storage: storage.map(str::to_owned),
        ..element("board", None)
    };
    let old = browsers.open("notes", &app(Some("a"))).unwrap();
    let old_outbox = old.outbox.clone();
    // Flood the report queue well past BACKLOG, then queue a control event.
    for n in 0..(BACKLOG + 64) {
        noisy.outbox.report(Event::Title(format!("title-{n}")));
    }
    old_outbox.control(Control::Failed("old view failed".to_owned()));
    // Replace the page before take() drains the old view's queued events.
    let replacement = browsers.open("notes", &app(Some("b"))).unwrap();
    assert!(!Rc::ptr_eq(&old, &replacement));
    old_outbox.report(Event::Title("stale title".to_owned()));
    old_outbox.control(Control::Verified);
    // Queue a control event for the replacement page past the noisy burst too.
    let (_, failed, _) = browsers.take();
    assert!(!failed);
    assert_eq!(replacement.failed(), None);
    assert_eq!(replacement.state.borrow().title, "");

    // Now verify the replacement page's own control event survives a burst.
    for n in 0..(BACKLOG + 64) {
        noisy.outbox.report(Event::Title(format!("burst-{n}")));
    }
    replacement
        .outbox
        .control(Control::Failed("sandbox failed".to_owned()));
    let (_, failed, _) = browsers.take();
    assert!(failed);
    assert_eq!(replacement.failed().as_deref(), Some("sandbox failed"));
}

#[test]
fn covered_or_clipped_pages_hide() {
    let at = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
    let page = at(0., 0., 100., 100.);
    assert!(shows(page, &[]));
    assert!(shows(page, &[at(100., 0., 20., 20.)]));
    assert!(!shows(page, &[at(90., 90., 20., 20.)]));
    assert!(!shows(at(0., 0., 0., 100.), &[]));
}

#[test]
fn presses_outside_or_on_an_overlay_do_not_hit_a_page() {
    let at = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
    let page = Some(at(10., 10., 100., 100.));
    let cover = [at(50., 50., 40., 40.)];
    assert!(press_hits_page(point(px(20.), px(20.)), page, &cover));
    assert!(!press_hits_page(point(px(60.), px(60.)), page, &cover));
    assert!(!press_hits_page(point(px(5.), px(5.)), page, &cover));
    assert!(!press_hits_page(point(px(20.), px(20.)), None, &[]));
}

#[test]
fn a_document_hands_back_only_the_keys_it_lists() {
    use {
        super::sealed::Reported,
        moonframe_core::{Chord, Document, DocumentSource},
    };
    let mut browsers = browsers();
    let document = Document {
        look: Look::default(),
        id: "brief".to_owned(),
        source: DocumentSource::Html(String::new()),
        link: Some(Data::from("link")),
        held: false,
        scroll: None,
        scroll_to: None,
        select: None,
        editable: false,
        change: None,
        done: None,
        find: None,
        find_index: None,
        found: None,
        app_keys: ["/", "alt-down"]
            .into_iter()
            .map(|name| Chord::parse_typed(name).unwrap())
            .collect(),
    };
    let page = browsers
        .open_document("reader", &document, "<p>acme</p>", false)
        .unwrap();
    let key = |key: &str, alt| {
        Event::Document(Reported::Key {
            key: key.to_owned(),
            alt,
            shift: false,
        })
    };
    page.outbox.report(key("/", false));
    page.outbox.report(key("down", false));
    page.outbox.report(key("down", true));
    page.outbox.report(key("escape", false));
    page.outbox
        .report(Event::Document(Reported::link("https://acme.example/", "")));
    let (sends, _, keys) = browsers.take();
    let typed: Vec<(&str, bool)> = keys
        .iter()
        .map(|(from, typed)| {
            assert!(Rc::ptr_eq(from, &page));
            (typed.key.as_str(), typed.modifiers.alt)
        })
        .collect();
    assert_eq!(typed, [("/", false), ("down", true)]);
    // Keys are never messages for the mod; its link still is.
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].0, "reader");
    // A browser's page hands back nothing, whatever it reports.
    let web = browsers.open("reader", &element("web", None)).unwrap();
    web.outbox.report(key("/", false));
    let (_, _, keys) = browsers.take();
    assert!(keys.is_empty());
}

#[test]
fn a_page_in_another_window_keeps_its_place_while_that_window_is_open() {
    let mut browsers = browsers();
    let [main, own] = [1, 2].map(gpui_kit::WindowId::from);
    // Three beside the chat, and one in a window that draws once.
    browsers.draw_in(own);
    let moved = browsers.open("docs", &element("moved", None)).unwrap();
    browsers.pages();
    for _ in 0..4 {
        browsers.draw_in(main);
        for id in ["a", "b", "c"] {
            browsers.open("docs", &element(id, None)).unwrap();
        }
        browsers.pages();
    }
    // However often the main window draws, the other's page is on screen.
    browsers.draw_in(main);
    assert!(browsers.open("docs", &element("d", None)).is_err());
    // Drawn in the main window, it is the same page, and stays as its
    // window closes.
    let back = browsers.open("docs", &element("moved", None)).unwrap();
    assert!(Rc::ptr_eq(&moved, &back));
    browsers.pages();
    browsers.windows_closed(&[main]);
    browsers.draw_in(main);
    let kept = browsers.open("docs", &element("moved", None)).unwrap();
    assert!(Rc::ptr_eq(&moved, &kept));
    // One only a closed window showed goes with it.
    browsers.draw_in(own);
    browsers.open("docs", &element("moved", None)).unwrap();
    browsers.pages();
    browsers.windows_closed(&[main]);
    browsers.draw_in(main);
    let new = browsers.open("docs", &element("moved", None)).unwrap();
    assert!(!Rc::ptr_eq(&moved, &new));
}

#[test]
fn pages_an_open_window_draws_no_more_give_their_places_to_new_ones() {
    let mut browsers = browsers();
    let [main, settings] = [1, 2].map(gpui_kit::WindowId::from);
    browsers.draw_in(settings);
    for id in ["a", "b", "c", "d"] {
        browsers.open("docs", &element(id, None)).unwrap();
    }
    browsers.pages();
    browsers.draw_in(main);
    assert!(browsers.open("docs", &element("e", None)).is_err());
    browsers.pages();
    // Settings goes on to its own list: it draws, but asks for no pages.
    browsers.leave_window(settings);
    browsers.draw_in(main);
    browsers.open("docs", &element("e", None)).unwrap();
    browsers.pages();
    // Drawn there again, they are on screen again.
    browsers.draw_in(settings);
    for id in ["b", "c", "d"] {
        browsers.open("docs", &element(id, None)).unwrap();
    }
    browsers.pages();
    browsers.draw_in(main);
    browsers.open("docs", &element("e", None)).unwrap();
    assert!(browsers.open("docs", &element("f", None)).is_err());
}

#[test]
fn a_resume_address_only_applies_when_the_page_is_created() {
    let mut browsers = browsers();
    let mut spec = element("chat", Some("https://start.test/"));
    let page = browsers.open("docs", &spec).unwrap();
    page.state.borrow_mut().pending = None;
    spec.resume_url = Some("https://later.test/".to_owned());
    let live = browsers.open("docs", &spec).unwrap();
    assert!(Rc::ptr_eq(&page, &live));
    assert!(live.state.borrow().pending.is_none());
    browsers.close("docs/chat");
    let back = browsers.open("docs", &spec).unwrap();
    assert_eq!(back.state.borrow().pending, spec.resume_url);
}
