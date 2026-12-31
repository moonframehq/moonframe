//! An agent in the app's other windows: a mod's own, and Settings. Its
//! pointer is drawn where the element is, and in no other window.

use {
    super::*,
    crate::presence::may_act,
    gpui_kit::{AnyWindowHandle, Bounds, Pixels},
    moonframe_core::ViewAct,
    std::sync::mpsc,
};
#[cfg(feature = "connections")]
use {
    crate::agent_access::answer_to,
    moonframe_core::SHELL,
    serde_json::{Value, json},
    std::time::Duration,
};

const OPENS: &str = r#"
return mod {
	agents = { view = true },
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "tool" or msg == "prefs" then
			return state, { { to = "app:window", msg = { open = msg } } }
		end
		logged(state, msg)
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "open-tool", height = 30, msg = "tool", ui.text "Tool" },
			ui.row { class = "open-prefs", height = 30, msg = "prefs", ui.text "Prefs" },
		})
	end,
}
"#;

/// Rows to tick, the last ones scrolled away, and a field.
const ROWS: &str = r#"
	init = function() return { done = "", note = "" } end,
	update = function(state, msg)
		if type(msg) == "table" then state.note = msg.value else state.done ..= msg end
		return state
	end,
	view = function(state)
		local rows = {}
		for i = 1, 40 do
			table.insert(rows, ui.row { class = `row-{i}`, height = 30, shrink = false, msg = `{i},`, accessibility_label = `Row {i}`, ui.text(`Row {i}`) })
		end
		return ui.column { grow = true, scroll = true,
			ui.input { id = "note", placeholder = "Note", change = "note" },
			table.unpack(rows) }
	end,
}
"#;

/// The mods `tool`, in a window of its own, and `prefs`, a page of Settings.
fn app(cx: &mut TestAppContext) -> Window<'_> {
    let dir = folder(OPENS);
    let mods = [
        (
            "tool",
            "agents = { view = true }, window = { size = { width = 480, height = 320 } },",
        ),
        (
            "keys",
            r#"guarded = true, agents = { view = "point" }, region = "settings", tab = { title = "Keys", icon = "lock" },"#,
        ),
        (
            "prefs",
            r#"agents = { view = true }, region = "settings", tab = { title = "Prefs", icon = "settings" },"#,
        ),
    ];
    for (name, says) in mods {
        let place = dir.path().join("mods").join(name);
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(
            place.join("main.luau"),
            format!("return mod {{ {says}{ROWS}"),
        )
        .unwrap();
    }
    open_in(cx, dir)
}

/// The window opened by a click on `selector`.
fn opened(window: &mut Window<'_>, selector: &'static str) -> AnyWindowHandle {
    let before = window.cx.update(|_, cx| cx.windows());
    window.click(selector);
    window.settle();
    let after = window.cx.update(|_, cx| cx.windows());
    let new = after.into_iter().find(|handle| !before.contains(handle));
    new.expect("a new window")
}

fn settle(own: &mut VisualTestContext) {
    for _ in 0..4 {
        own.run_until_parked();
        own.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.refresh();
        });
        own.run_until_parked();
    }
}

fn reference(window: &mut Window<'_>, of: &str, name: &str) -> String {
    let app = window.app.clone();
    window.cx.read_entity(&app, |app, cx| {
        let tree = app.read_for_agent(of, &|_| true, cx).unwrap();
        let found = tree.nodes.iter().find(|node| node.name == name);
        found.expect(name).reference.clone()
    })
}

fn points(window: &mut Window<'_>, of: &str, name: &str) -> mpsc::Receiver<bool> {
    let reference = reference(window, of, name);
    let app = window.app.clone();
    let seen = window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.agent_points("elsewhere", (of, &reference), Some("Here"), cx)
        })
    });
    seen.unwrap().unwrap()
}

fn glows(window: &mut Window<'_>) -> Vec<(Option<Bounds<Pixels>>, Option<String>)> {
    let app = window.app.clone();
    window.cx.read_entity(&app, |app, _| app.presence.pointed())
}

fn state(window: &mut Window<'_>, of: &str) -> String {
    let app = window.app.clone();
    window.cx.read_entity(&app, |app, _| {
        let state = app.workspace.slot(of).unwrap().state().unwrap();
        format!("{:?}", state.unwrap())
    })
}

/// Points at a row scrolled away, then clicks and types there, in the window
/// `handle` that shows the mod `of`.
fn works_there(window: &mut Window<'_>, handle: AnyWindowHandle, of: &str) {
    let mut own = VisualTestContext::from_window(handle, window.cx);
    settle(&mut own);
    let seen = points(window, of, "Row 35");
    // Frames of the main window say nothing of an element that is not there.
    window.settle();
    settle(&mut own);
    assert_eq!(seen.try_recv(), Ok(true), "{of}: it is drawn");
    let row = own.debug_bounds("row-35").unwrap();
    let shown = glows(window);
    assert_eq!(shown.len(), 1);
    assert!(shown[0].0.unwrap().intersects(&row), "{shown:?} at {row:?}");
    // A press in the main window is seen as one there, not here.
    own.simulate_click(row.center(), Modifiers::default());
    settle(&mut own);
    assert!(glows(window).is_empty());
    assert!(state(window, of).contains("35,"));

    // An act shows there, with a pill of its own, and runs in that window.
    let app = window.app.clone();
    let acts = |window: &mut Window<'_>,
                own: &mut VisualTestContext,
                who: &str,
                name: &str,
                act: ViewAct| {
        let reference = reference(window, of, name);
        let (plan, seen) = own.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.agent_goes(who, of, &reference, &act, cx).unwrap()
            })
        });
        settle(own);
        assert_eq!(seen.unwrap().try_recv(), Ok(true), "{of}: {name}");
        let done = own.update(|own, cx| {
            app.update(cx, |app, cx| {
                app.agent_acts(who, (of, &reference, &act), &plan, own, cx)
            })
        });
        settle(own);
        done
    };
    let who = format!("worker-{of}");
    acts(window, &mut own, &who, "Row 2", ViewAct::Click).unwrap();
    assert!(state(window, of).contains("35,2,"));
    acts(
        window,
        &mut own,
        &who,
        "Note",
        ViewAct::Fill("typed".into()),
    )
    .unwrap();
    assert!(state(window, of).contains("typed"), "{}", state(window, of));
    window.settle();
    assert!(own.debug_bounds("agent-Pause").is_some());
    assert!(!window.shows("agent-Pause"), "it is in the other window");

    // The user at work in the main window is not where the agent is.
    let away = window.bounds("open-prefs");
    let left = point(
        away.left() + px(2.),
        window.bounds("open-tool").top() - px(4.),
    );
    window.click_at(left);
    assert!(may_act(&who).is_ok());
    let row = own.debug_bounds("row-3").unwrap().center();
    own.simulate_click(row, Modifiers::default());
    settle(&mut own);
    assert!(own.debug_bounds("agent-Resume").is_some());
    let resume = own.debug_bounds("agent-Resume").unwrap().center();
    own.simulate_click(resume, Modifiers::default());
    settle(&mut own);
    assert!(may_act(&who).is_ok());
}

#[gpui_kit::test]
fn an_agent_works_in_a_mods_own_window(cx: &mut TestAppContext) {
    let mut window = app(cx);
    let handle = opened(&mut window, "open-tool");
    works_there(&mut window, handle, "tool");
    // With the window gone it is not looked for there.
    let _ = window
        .cx
        .update(|_, cx| handle.update(cx, |_, window, _| window.remove_window()));
    window.settle();
    let app = window.app.clone();
    assert!(
        window
            .cx
            .read_entity(&app, |app, _| app.agent_view("tool").is_err())
    );
    assert!(
        window
            .cx
            .read_entity(&app, |app, cx| app.home_of("tool", cx).is_none())
    );
}

#[cfg(feature = "connections")]
#[gpui_kit::test]
fn an_agent_works_in_a_page_of_settings(cx: &mut TestAppContext) {
    // Settings reads its connections on a thread of its own.
    cx.executor().allow_parking();
    let mut window = app(cx);
    let handle = opened(&mut window, "open-prefs");
    works_there(&mut window, handle, "prefs");
}

/// Asks as an agent's thread does, the windows drawing meanwhile.
#[cfg(feature = "connections")]
fn asks(window: &mut Window<'_>, tool: &str, args: Value) -> Value {
    let windows = window.cx.update(|_, cx| {
        crate::app::main_windows(cx)
            .remove(0)
            .read(cx)
            .windows_for_tests(cx)
    });
    let line = json!({ "tool": tool, "args": args }).to_string();
    let call = std::thread::spawn(move || answer_to(&windows, "guide".to_owned(), &line));
    while !call.is_finished() {
        window.settle();
        for handle in window.cx.update(|_, cx| cx.windows()) {
            settle(&mut VisualTestContext::from_window(handle, window.cx));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    call.join().unwrap()
}

#[cfg(feature = "connections")]
#[gpui_kit::test]
fn an_agent_shows_the_way_to_a_page_of_settings(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut window = app(cx);
    let said = |told: Value| match told["text"].as_str() {
        Some(text) => text.to_owned(),
        None => panic!("{told}"),
    };
    let offers = said(asks(&mut window, "look", json!({})));
    assert!(offers.contains("# app:settings"), "{offers}");
    let pages = said(asks(&mut window, "look", json!({ "mod": "app:settings" })));
    assert!(pages.contains("Settings is closed"), "{pages}");
    assert!(pages.contains("[prefs]: once open"), "{pages}");
    let connections = "[app:connections]: only the user uses it";
    assert!(pages.contains(connections), "{pages}");

    // Pointing opens it first.
    let args = json!({ "mod": "app:settings", "ref": "prefs", "say": "In here" });
    let told = said(asks(&mut window, "point", args));
    assert!(told.contains("It glows"), "{told}");
    let handle = window.cx.update(|_, cx| cx.windows())[1];
    let mut own = VisualTestContext::from_window(handle, window.cx);
    let row = own.debug_bounds("settings-Prefs").unwrap();
    assert_eq!(glows(&mut window), [(
        Some(row),
        Some("In here".to_owned())
    )]);

    // A click opens another page, and one there is pointed at like any.
    let to = |page: &str| json!({ "mod": "app:settings", "ref": page, "action": "click" });
    let told = said(asks(&mut window, "act", to("app:connections")));
    assert!(told.contains("Only the user"), "{told}");
    assert!(own.debug_bounds("row-1").is_none());
    let told = said(asks(&mut window, "act", to("prefs")));
    assert!(told.contains("mod `prefs`"), "{told}");
    let row = reference(&mut window, "prefs", "Row 30");
    let args = json!({ "mod": "prefs", "ref": row });
    let told = said(asks(&mut window, "point", args));
    assert!(told.contains("It glows"), "{told}");
    let row = own.debug_bounds("row-30").unwrap();
    assert!(glows(&mut window)[0].0.unwrap().intersects(&row));

    // One of secrets is there to point at, and its text and clicks are not.
    let told = said(asks(&mut window, "act", to("keys")));
    assert!(told.contains("mod `keys`"), "{told}");
    let told = said(asks(&mut window, "look", json!({ "mod": "keys" })));
    assert!(told.contains("Row 3"), "{told}");
    let row = reference(&mut window, "keys", "Row 3");
    let click = json!({ "mod": "keys", "ref": row, "action": "click" });
    let told = asks(&mut window, "act", click);
    assert!(
        told["error"].as_str().unwrap().contains("only the user"),
        "{told}"
    );
    assert!(!state(&mut window, "keys").contains("3,"));
    let args = json!({ "mod": "keys", "ref": row });
    let told = said(asks(&mut window, "point", args));
    assert!(told.contains("It glows"), "{told}");

    // Another page has nothing of what was pointed at.
    let other = own.debug_bounds("settings-Connections").unwrap().center();
    own.simulate_click(other, Modifiers::default());
    settle(&mut own);
    assert!(glows(&mut window).is_empty());
    let told = asks(&mut window, "act", to("Nowhere"));
    assert!(
        told["error"].as_str().unwrap().contains("no page"),
        "{told}"
    );
    assert!(!window.shows("agent-Pause"), "{SHELL} has nobody at work");
}

#[cfg(feature = "connections")]
#[gpui_kit::test]
fn agents_show_the_way_to_one_page_together(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut window = app(cx);
    let args = json!({ "mod": "app:settings", "ref": "prefs" });
    let told = asks(&mut window, "point", args);
    assert!(told["error"].is_null(), "{told}");
    let handle = window.cx.update(|_, cx| cx.windows())[1];
    let mut own = VisualTestContext::from_window(handle, window.cx);
    let app = window.app.clone();
    let seen = own.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.agent_points_at_page("another", ("prefs", "Prefs"), None, cx)
        })
    });
    settle(&mut own);
    assert_eq!(seen.unwrap().unwrap().try_recv(), Ok(true));
    let row = own.debug_bounds("settings-Prefs");
    assert_eq!(glows(&mut window), [(row, None), (row, None)]);
}

/// Settings opened at Prefs by the agent `guide`.
#[cfg(feature = "connections")]
fn at_prefs(window: &mut Window<'_>) -> (VisualTestContext, AnyWindowHandle) {
    let to = json!({ "mod": "app:settings", "ref": "prefs", "action": "click" });
    let told = asks(window, "act", to);
    assert!(told["error"].is_null(), "{told}");
    let handle = window.cx.update(|_, cx| cx.windows())[1];
    (VisualTestContext::from_window(handle, window.cx), handle)
}

#[cfg(feature = "connections")]
#[gpui_kit::test]
fn an_agent_opening_a_page_shows_and_can_be_paused(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut window = app(cx);
    let (mut own, _) = at_prefs(&mut window);
    let app = window.app.clone();
    let seen = own.update(|own, cx| {
        app.update(cx, |app, cx| {
            app.agent_goes_to_page("opens", "keys", own, cx)
        })
    });
    settle(&mut own);
    assert_eq!(seen.unwrap().try_recv(), Ok(true));
    assert!(own.debug_bounds("agent-Pause").is_some());
    let row = own.debug_bounds("row-1").unwrap().center();
    own.simulate_click(row, Modifiers::default());
    settle(&mut own);
    assert!(may_act("opens").unwrap_err().contains("paused"));

    // Its pill is lost with a presence of its own, and comes back there.
    own.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.presence = crate::presence::Presence::default();
            app.agent_waits("opens", "app:settings", cx);
        });
    });
    window.settle();
    settle(&mut own);
    assert!(!window.shows("agent-Resume"), "Settings has it");
    let resume = own.debug_bounds("agent-Resume").unwrap().center();
    own.simulate_click(resume, Modifiers::default());
    settle(&mut own);
    assert!(may_act("opens").is_ok());
}

#[cfg(feature = "connections")]
#[gpui_kit::test]
fn pages_with_one_title_are_told_apart(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(OPENS);
    for name in ["first", "second"] {
        let place = dir.path().join("mods").join(name);
        std::fs::create_dir_all(&place).unwrap();
        let says = r#"agents = { view = true }, region = "settings", tab = { title = "Prefs", icon = "settings" },"#;
        std::fs::write(
            place.join("main.luau"),
            format!("return mod {{ {says}{ROWS}"),
        )
        .unwrap();
    }
    let mut window = open_in(cx, dir);
    for name in ["first", "second"] {
        let to = json!({ "mod": "app:settings", "ref": name, "action": "click" });
        let told = asks(&mut window, "act", to);
        let text = told["text"].as_str().unwrap_or_default();
        assert!(text.contains(&format!("mod `{name}`")), "{told}");
    }
}
