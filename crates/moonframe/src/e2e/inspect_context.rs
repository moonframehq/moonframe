//! A pick tells an agent more than where an element was built: what a
//! click on it sends, and the live state of the mod that drew it, kept
//! current while it stays selected.

use {super::*, crate::inspect, moonframe_core::Data};

/// A shell whose state holds a count and a label, with a button to bump it.
const SHELL: &str = r#"
return mod {
	init = function() return { log = "", count = 7, label = "hello" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.bump then state.count += msg.bump
		else logged(state, tostring(msg)) end
	end,
	view = function(state)
		return shell(state, ui.row { class = "target",
			ui.button { `Bump {state.count}`, msg = { bump = 1 } } })
	end,
}"#;

#[gpui_kit::test]
fn dismiss_clears_the_live_agent_pick_only_in_its_own_window(cx: &mut TestAppContext) {
    use crate::launch::agent;
    let mut other = cx.new_app();
    let mut older = open(cx, SHELL);
    let mut newer = open(&mut other, SHELL);
    let (mut host, bridge) = agent::connect_in_process_for_test();
    let pick = |window: &mut Window<'_>| {
        window
            .app
            .update(window.cx, |app, cx| app.toggle_inspect(cx));
        window.settle();
        window.click("target");
        assert!(agent::has_pick_for_test());
    };
    pick(&mut older);
    pick(&mut newer);
    let file = crate::app::selection_file();
    let saved = std::fs::read_to_string(&file).unwrap();
    older.app.update(older.cx, |app, cx| app.dismiss(cx));
    assert!(agent::has_pick_for_test());
    newer.app.read_with(newer.cx, |app, _| {
        assert!(app.inspector.agent_pick.as_ref().unwrap().is_current());
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);

    pick(&mut older);
    pick(&mut newer);
    older.app.update(older.cx, |app, cx| {
        app.deliver(
            moonframe_core::SHELL,
            Data::map([("bump", Data::Integer(3))]),
            cx,
        );
        app.inspector.reported = None;
        assert!(!app.refresh_selection());
        assert!(app.inspector.superseded);
        app.dismiss(cx);
    });
    assert!(agent::has_pick_for_test());
    // The real hit in the newer window feeds the same property sheet as Rune.
    // A read-only attachment cannot authorize a patch.
    let (tx, rx) = std::sync::mpsc::channel();
    newer.app.update(newer.cx, |app, _| {
        host.install(
            &mut app.workspace,
            Arc::new(move || {
                let _ = tx.send(());
            }),
        );
    });
    let worker = std::thread::spawn(move || {
        bridge.handle_review_command(&serde_json::json!({"review":"properties"}))
    });
    rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    newer.app.update(newer.cx, |app, _| {
        host.drain_live(&mut app.workspace);
    });
    let sheet = worker.join().unwrap();
    assert_eq!(sheet["measured"]["renderer"], "gpui", "{sheet}");
    assert_eq!(sheet["choices"], serde_json::json!([]));
    newer.app.update(newer.cx, |app, cx| app.dismiss(cx));
    assert!(!agent::has_pick_for_test());
    agent::clear_pick_for_test();
}

#[gpui_kit::test]
fn a_pick_carries_the_live_state_and_what_a_click_sends(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.toggle_inspect(cx));
    window.settle();
    window.click("target");
    let report = app.read_with(window.cx, |app, _| {
        let selected = app.inspector.selected.as_ref().expect("a pick");
        inspect::report(selected, &app.workspace)
    });
    assert!(report.contains("count = 7,"), "{report}");
    assert!(report.contains("label = \"hello\","), "{report}");
    assert!(report.contains(" px\n"), "{report}");

    // The saved report follows the state while the element stays selected.
    app.update(window.cx, |app, cx| {
        app.deliver(
            moonframe_core::SHELL,
            Data::map([("bump", Data::Integer(3))]),
            cx,
        );
        app.refresh_selection();
    });
    let saved = app.read_with(window.cx, |app, _| app.inspector.saved.clone());
    assert!(
        saved
            .as_deref()
            .is_some_and(|saved| saved.contains("count = 10,")),
        "{saved:?}"
    );
}

#[gpui_kit::test]
fn a_picked_button_says_what_its_click_sends(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.toggle_inspect(cx));
    window.settle();
    // The button sits at the row's left end; the row spans the window.
    let row = window.bounds("target");
    window.click_at(row.origin + point(px(12.), row.size.height / 2.));
    let report = app.read_with(window.cx, |app, _| {
        app.inspector
            .leaf
            .as_ref()
            .map(|leaf| inspect::report(leaf, &app.workspace))
    });
    let report = report.expect("a pick");
    assert!(
        report.contains("a click sends { bump = 1, } to its mod's update"),
        "{report}"
    );
}

#[gpui_kit::test]
fn a_pick_saved_by_another_window_since_stays(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.toggle_inspect(cx));
    window.settle();
    window.click("target");
    let file = crate::app::selection_file();
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("count = 7,")
    );

    // Another window picks: its report is the one agents read from now on.
    std::fs::write(&file, "another window's pick").unwrap();
    app.update(window.cx, |app, cx| {
        app.deliver(
            moonframe_core::SHELL,
            Data::map([("bump", Data::Integer(3))]),
            cx,
        );
        app.refresh_selection();
        // Nor does dropping this window's selection take theirs away.
        app.dismiss(cx);
    });
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "another window's pick"
    );
}

const INSPECT_LAYOUT: &str = include_str!("../../../moonframe-core/fixtures/inspect-layout.luau");

#[gpui_kit::test]
fn change_this_picks_without_taking_the_agent_selection(cx: &mut TestAppContext) {
    let source = r#"
return mod {
    subscribe = { "app/inspect" },
    init = function() return { log = "" } end,
    update = function(state, msg)
        if msg.topic == "app/inspect" and msg.value.picked then
            state.log = if msg.value.report then "leaked" else msg.value.mod
        end
    end,
    view = function(state)
        return ui.column {
            ui.row { class = "arm", command = "pick-element", ui.text("pick") },
            ui.row { class = "target", ui.text("element") },
            ui.text("log:" .. state.log),
        }
    end,
}"#;
    let mut window = open(cx, source);
    let file = crate::app::selection_file();
    std::fs::write(&file, "previous selection").unwrap();
    window.click("arm");
    window.click("target");
    assert_eq!(window.log(), "shell");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "previous selection");
}

#[gpui_kit::test]
fn layout_only_click_never_writes_a_report_or_consumes_capture(cx: &mut TestAppContext) {
    use moonframe_core::{CaptureGrant, CapturePicker, SHELL};
    let mut window = open(cx, INSPECT_LAYOUT);
    let file = crate::app::selection_file();
    std::fs::write(&file, "previous selection").unwrap();
    let app = window.app.clone();
    app.update(window.cx, |app, _| {
        app.workspace.arm_capture(
            CapturePicker::new(
                CaptureGrant {
                    owner: SHELL,
                    inputs: &[],
                },
                |_| panic!("layout inspection consumed a capture grant"),
            )
            .with_action(),
        );
    });
    for (label, result) in [
        ("descendant", "studio.select/second"),
        ("private", "miss"),
        ("duplicate", "miss"),
        ("escape", "miss"),
    ] {
        window.click("arm");
        assert_eq!(window.log(), "armed/0/0");
        if label == "escape" {
            window.keys("escape");
        } else {
            window.click(label);
        }
        assert_eq!(window.log(), format!("{result}/0/0"));
        app.read_with(window.cx, |app, _| {
            assert!(!app.inspector.picking);
            assert!(app.inspector.selected.is_none());
            assert!(app.workspace.capture_pick_revision(SHELL).is_some());
        });
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "previous selection"
        );
    }
}

#[gpui_kit::test]
fn layout_only_does_not_rebind_a_stale_hover(cx: &mut TestAppContext) {
    let mut window = open(cx, INSPECT_LAYOUT);
    window.click("arm");
    let at = window.bounds("descendant").center();
    window.cx.simulate_mouse_move(at, None, Modifiers::none());
    window.settle();
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        let old = app.inspector.hovered.as_ref().unwrap().placed.clone();
        assert!(old.crumb.picked_action.is_some());
        app.deliver(moonframe_core::SHELL, Data::from("redraw"), cx);
        app.select(Some(old), cx);
    });
    window.settle();
    assert_eq!(window.log(), "miss/0/1");
    assert!(!crate::app::selection_file().exists());
}
