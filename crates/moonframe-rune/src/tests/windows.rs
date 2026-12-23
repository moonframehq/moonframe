//! Mods in windows of their own: two Rune windows, each with its own `Ui`,
//! drawing from one workspace.

use {
    crate::{tests::*, windows},
    moonframe_core::{Edit, EditChange},
};

/// A shell that shows a count, and a mod `counter` whose button adds to it
/// and which says whether its window is in front.
fn app() -> TempDir {
    let dir = folder(
        r#"return mod {
            init = function(previous) return previous or { count = 0 } end,
            update = function(state, msg)
                if msg == "add" then state.count += 1 end
            end,
            view = function(state)
                return ui.column { ui.text { `count {state.count}` } }
            end,
        }"#,
    );
    let counter = dir.path().join("mods/counter");
    std::fs::create_dir_all(&counter).unwrap();
    let source = r#"return mod {
        title = "Counter",
        window = { size = { width = 300, height = 200 } },
        view = function(state, app)
            return ui.column {
                ui.button { "Add", msg = "add", to = "shell" },
                ui.input { id = "note", value = "bold" },
                ui.text { `active {app.window.active}` },
            }
        end,
    }"#;
    std::fs::write(counter.join("main.luau"), source).unwrap();
    dir
}

/// The main window and the counter's, drawing from one workspace.
fn windows(dir: &Path) -> (Runtime<Ui>, Runtime<Ui>) {
    let main = Ui::open(dir.to_owned(), None);
    let side = Ui::for_window(&main, "counter");
    let mut main = Runtime::new(main, view, (800., 600.), Env::new(true, 2.));
    let mut side = Runtime::new(side, view, (300., 200.), Env::new(true, 2.));
    // The first main poll publishes the system appearance. Let both windows
    // consume that generation before measuring the wakes caused by a click.
    settle(&mut main);
    polled(&mut main);
    polled(&mut side);
    (main, side)
}

/// One poll, as Rune runs it when a window is woken, then the frames to draw.
fn polled(window: &mut Runtime<Ui>) {
    window.update(|ui, tx| {
        poll(ui, 0., tx);
    });
    settle(window);
}

#[test]
fn a_mods_window_draws_the_mod_and_its_clicks_reach_the_main_window() {
    let dir = app();
    let (mut main, mut side) = windows(dir.path());
    assert!(shows(&side, "Add"), "the window draws its mod");
    assert!(!shows(&side, "count 0"), "and not the shell");
    assert!(shows(&main, "count 0"));
    let add = rect_of(&side, |element| element.text.as_deref() == Some("Add"));
    click_at(&mut side, add);
    // The window that changed the workspace wakes the others, whose poll
    // finds the change and draws it.
    polled(&mut side);
    assert!(drawn_again(&mut main), "the main window hears of the click");
    settle(&mut main);
    assert!(shows(&main, "count 1"), "the main window draws the click");
    assert!(!drawn_again(&mut main), "and only once");
    assert!(!drawn_again(&mut side), "nor does its own change come back");
}

#[test]
fn only_an_instant_local_change_can_skip_the_second_main_wake() {
    for speed in [0, 1] {
        let dir = app();
        std::fs::write(
            dir.path().join("style.luau"),
            format!("return style {{ animation_speed = {speed} }}"),
        )
        .unwrap();
        let mut ui = Ui::open(dir.path(), None);
        let spec = rune::AppSpec::new("test", (800., 600.), unused_init, view);
        let mut host = rune::App::new(spec);
        windows::add(&mut host, &mut ui);
        let side = Ui::for_window(&ui, "counter");
        let peers = ui.mod_windows.len();
        assert!(peers > 0);
        let mut main = Runtime::new(ui, view, (800., 600.), Env::new(true, 2.));
        settle(&mut main);
        polled(&mut main);
        side.others_changed();

        let (trace, records) = interactions::capture(&["workspace_notify"]);
        let _trace = tracing::dispatcher::set_default(&trace.dispatch());
        main.update(|ui, _| ui.send("shell", "shell", Data::from("add")));
        settle(&mut main);
        assert!(drawn_again(&mut main));
        settle(&mut main);
        assert!(shows(&main, "count 1"));
        assert!(side.others_changed());
        assert!(!side.others_changed());
        assert!(!drawn_again(&mut main));
        let wake = records.try_recv().unwrap();
        assert_eq!(wake["wake_main"], (speed != 0).to_string());
        assert_eq!(
            wake["windows"],
            (peers + usize::from(speed != 0)).to_string()
        );
        assert!(records.try_recv().is_err());

        main.update(|ui, _| ui.send("shell", "provider:files", Data::from("refresh")));
        assert!(main.state.workspace().has_outgoing());
        assert!(drawn_again(&mut main));
        let wake = records.try_recv().unwrap();
        assert_eq!(wake["wake_main"], "true");
        assert_eq!(wake["windows"], (peers + 1).to_string());
    }
}

#[test]
fn a_provider_reply_during_a_local_poll_still_wakes_the_main_window() {
    let dir = app();
    std::fs::write(
        dir.path().join("style.luau"),
        "return style { animation_speed = 0 }",
    )
    .unwrap();
    let (mut main, mut side) = windows(dir.path());
    let (wake, wakes) = channel();
    let (notify, events) = provider_events(Arc::new(move || wake.send(()).unwrap()));
    main.state.events = Some(events);
    let provider = Handle::new("feed", dir.path(), Data::Nil, notify);
    let (trace, records) = interactions::capture(&["workspace_notify"]);
    let _trace = tracing::dispatcher::set_default(&trace.dispatch());

    main.update(|ui, _| ui.send("shell", "shell", Data::from("add")));
    provider.send("shell", Data::from("add"));
    wakes.try_recv().unwrap();
    assert!(drawn_again(&mut main));
    settle(&mut main);
    assert!(shows(&main, "count 2"));
    assert_eq!(records.try_recv().unwrap()["wake_main"], "true");
    assert!(drawn_again(&mut side));
    assert!(!drawn_again(&mut side));
    assert!(!drawn_again(&mut main));

    // The next local action can use the fast path again.
    main.update(|ui, _| ui.send("shell", "shell", Data::from("add")));
    assert!(drawn_again(&mut main));
    settle(&mut main);
    assert!(shows(&main, "count 3"));
    assert_eq!(records.try_recv().unwrap()["wake_main"], "false");
    assert!(drawn_again(&mut side));
    assert!(!drawn_again(&mut main));
    assert!(records.try_recv().is_err());
    assert!(wakes.try_recv().is_err());
}

/// Whether a poll would draw the window again.
fn drawn_again(window: &mut Runtime<Ui>) -> bool {
    let again = Rc::new(Cell::new(false));
    let told = Rc::clone(&again);
    window.update(move |ui, tx| told.set(poll(ui, 0., tx)));
    again.get()
}

#[test]
fn a_mods_window_tells_its_mod_when_it_is_in_front_and_when_it_closes() {
    let dir = app();
    let (mut main, mut side) = windows(dir.path());
    assert!(shows(&side, "active true"), "the main window's state");
    side.update(|ui, tx| {
        ui.opened = true;
        windows::focused(ui, false, tx);
    });
    polled(&mut side);
    assert!(shows(&side, "active false"), "its own window's state");
    side.update(windows::closed);
    polled(&mut side);
    polled(&mut main);
    assert!(shows(&side, "active true"), "back to the main window's");
    assert!(!side.state.opened);
    // A window that is closed is not brought back by losing focus.
    side.update(|ui, tx| windows::focused(ui, false, tx));
    polled(&mut side);
    assert!(shows(&side, "active true"));
}

#[test]
fn every_mod_gets_a_window_sized_as_it_asks() {
    let dir = app();
    let mut main = Ui::open(dir.path().to_owned(), None);
    let spec = rune::AppSpec::new("test", (800., 600.), unused_init, view);
    let mut app = rune::App::new(spec);
    windows::add(&mut app, &mut main);
    assert!(main.mod_windows.contains_key("counter"));
    assert!(!main.mod_windows.contains_key(moonframe_core::SHELL));
    // The main window's handle, then each mod's.
    assert_eq!(main.shared.handles().len(), 1 + main.mod_windows.len());
    let asked = moonframe_core::ModWindowSize {
        size: Some((300., 200.)),
        ..Default::default()
    };
    assert_eq!(windows::fitted(&asked), ((300., 200.), (280., 200.)));
    let unsaid = moonframe_core::ModWindowSize::default();
    assert_eq!(windows::fitted(&unsaid), ((420., 560.), (280., 240.)));
    let wide = moonframe_core::ModWindowSize {
        min_size: Some((640., 480.)),
        ..Default::default()
    };
    assert_eq!(windows::fitted(&wide), ((640., 560.), (640., 480.)));
}

#[test]
fn only_a_windows_own_commands_stay_in_a_mods_window() {
    for command in [Command::CloseWindow, Command::Minimize, Command::Maximize] {
        assert!(windows::window_command(command), "{command:?}");
    }
    for command in [
        Command::Quit,
        Command::Inspect,
        Command::ToggleTheme,
        Command::Reload,
    ] {
        assert!(!windows::window_command(command), "{command:?}");
    }
}

/// Bold, as a formatting button asks with `app:edit`.
fn bold() -> Edit {
    Edit {
        field: "note".to_owned(),
        change: EditChange::Wrap {
            before: "**".to_owned(),
            after: "**".to_owned(),
        },
        expected: None,
    }
}

/// What the workspace says went wrong, by mod.
fn problems(window: &Runtime<Ui>) -> Vec<String> {
    let workspace = window.state.workspace();
    workspace
        .problems()
        .iter()
        .map(|(name, problem)| format!("{name}: {problem}"))
        .collect()
}

#[test]
fn an_edit_goes_to_the_window_that_drew_its_field() {
    let dir = app();
    let main = Ui::open(dir.path().to_owned(), None);
    let side = Ui::for_window(&main, "counter");
    let mut main = Runtime::new(main, view, (800., 600.), Env::new(true, 2.));
    let mut side = Runtime::new(side, view, (300., 200.), Env::new(true, 2.));
    settle(&mut main);
    settle(&mut side);
    let key = "counter:note";
    assert_eq!(
        side.state.shared.field_window(key).as_deref(),
        Some("counter")
    );
    assert!(
        !main.state.fields.get_mut().contains_key(key),
        "the main window has no such field"
    );
    // The window that drew the field edits it.
    side.update(|ui, _| ui.apply_edit("counter", &bold()));
    let text = side.state.fields.get_mut()[key].edit.text.clone();
    assert!(text.contains("**"), "{text}");
    // With no window to hand it to, the main window says it has no such field.
    main.update(|ui, _| ui.edit_where_drawn("counter", bold()));
    assert!(
        problems(&main)
            .iter()
            .any(|problem| problem.contains("note")),
        "{:?}",
        problems(&main)
    );
}

#[test]
fn an_edit_for_a_mods_window_is_handed_to_it() {
    let dir = app();
    let mut main = Ui::open(dir.path().to_owned(), None);
    let spec = rune::AppSpec::new("test", (800., 600.), unused_init, view);
    let mut app = rune::App::new(spec);
    windows::add(&mut app, &mut main);
    main.shared.drew_field("counter:note", "counter");
    let mut main = Runtime::new(main, view, (800., 600.), Env::new(true, 2.));
    settle(&mut main);
    // Handed to the counter's window: the main window refuses nothing.
    main.update(|ui, _| ui.edit_where_drawn("counter", bold()));
    assert!(problems(&main).is_empty(), "{:?}", problems(&main));
}

#[test]
fn closed_on_a_mods_window_is_refused_on_rune() {
    let dir = app();
    let (mut main, _side) = windows(dir.path());
    main.update(|ui, tx| {
        ui.request(
            "shell",
            Request::Window(WindowRequest::Open {
                name: "counter".to_owned(),
                send: None,
                place: None,
                size: None,
                closed: Some(Data::from("counter closed")),
            }),
            tx,
        );
    });
    assert!(
        problems(&main)
            .iter()
            .any(|problem| problem.contains("`closed` is heard on GPUI only")),
        "{:?}",
        problems(&main)
    );
}

#[test]
fn a_windowless_mod_cannot_override_the_main_windows_system_appearance() {
    let dir = app();
    let main = Ui::open(dir.path(), None);
    let side = Ui::for_window(&main, "counter");
    let mut main = Runtime::new(main, view, (800., 600.), Env::new(false, 2.));
    // A not-yet-opened window can poll with its initial environment.
    let mut side = Runtime::new(side, view, (300., 200.), Env::new(true, 2.));
    settle(&mut main);
    for _ in 0..3 {
        polled(&mut main);
        polled(&mut side);
    }
    assert_eq!(main.state.workspace().system_dark(), Some(false));
    assert!(!side.state.dark);
    assert!(!drawn_again(&mut main));
    assert!(!drawn_again(&mut side));
}

/// Rune opens no window for a mounted copy: whoever asked hears so, and the
/// view it moved out comes back as it was.
#[test]
fn a_copy_refused_a_window_comes_back_as_it_was() {
    let dir = folder(
        r#"return mod {
            init = function() return { out = false, why = "" } end,
            update = function(state, msg)
                if msg == "out" then
                    state.out = true
                    return state, { { to = "app:window", msg = { open = "site", id = "page", closed = { gone = true } } } }
                elseif msg.gone then
                    state.out, state.why = false, msg.refused
                end
                return state
            end,
            view = function(state)
                return ui.column {
                    ui.button { "Move out", msg = "out" },
                    ui.text { if state.why ~= "" then "refused" else "asked nothing" },
                    not state.out and ui.mount { "site", id = "page" },
                }
            end,
        }"#,
    );
    let site = dir.path().join("mods/site");
    std::fs::create_dir_all(&site).unwrap();
    let source = r#"return mod {
        init = function() return { count = 0 } end,
        update = function(state) state.count += 1 return state end,
        view = function(state) return ui.button { `site {state.count}`, msg = "add" } end,
    }"#;
    std::fs::write(site.join("main.luau"), source).unwrap();
    let mut main = open(dir.path());
    let press = |main: &mut Runtime<Ui>, said: &str| {
        let button = rect_of(main, |element| element.text.as_deref() == Some(said));
        click_at(main, button);
        polled(main);
        polled(main);
    };
    press(&mut main, "site 0");
    assert!(shows(&main, "site 1"));
    press(&mut main, "Move out");
    assert!(shows(&main, "refused"), "the shell hears why");
    assert!(shows(&main, "site 1"), "the copy goes on as it was");
    main.update(|ui, _| {
        assert_eq!(ui.workspace().window_panes().count(), 0);
        assert!(ui.workspace().problems().is_empty());
    });
}
