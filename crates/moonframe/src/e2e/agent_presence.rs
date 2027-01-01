//! An agent at work in a window: its pointer goes to an element, scrolled
//! into view if need be, before the act is done, and the user can take over.

use {
    super::*,
    crate::{
        app::agents::Caller,
        presence::{Plan, Presence, may_act, still_may_act},
    },
    moonframe_core::{AgentTool, Data, SHELL, ViewAct},
    std::{collections::BTreeMap, sync::mpsc, time::Duration},
};

/// Boxes to tick in a box that shows the first few.
const CHORES: &str = r##"
return mod {
	agents = { view = true },
	init = function() return { log = "", ticked = {} } end,
	update = function(state, msg)
		state.ticked[msg] = not state.ticked[msg]
		logged(state, msg)
	end,
	view = function(state)
		local rows = {}
		for i = 1, 30 do
			local id = `chore-{i}`
			table.insert(rows, ui.row { class = id, height = 30, shrink = false, msg = id,
				ui.text(if state.ticked[id] then `[x] Chore {i}` else `[ ] Chore {i}`) })
		end
		return shell(state, ui.column { class = "chores", height = 150, scroll = true, table.unpack(rows) })
	end,
}
"##;

/// The same in a list, which builds only the rows near those that show.
const LISTED: &str = r##"
return mod {
	agents = { view = true },
	init = function() return { log = "" } end,
	update = function(state, msg) logged(state, msg) end,
	view = function(state)
		return shell(state, ui.column { class = "chores",
			ui.list { id = "chores", count = 200, row_height = 30, height = 150,
				row = function(i) return ui.row { class = `chore-{i}`, height = 30, msg = `chore-{i}`, ui.text(`[ ] Chore {i}`) } end },
		})
	end,
}
"##;

type Going = (Plan, Option<mpsc::Receiver<bool>>);

impl Window<'_> {
    fn goes(&mut self, who: &str, reference: &str) -> Going {
        let app = self.app.clone();
        self.cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.agent_goes(who, SHELL, reference, &ViewAct::Click, cx)
                    .unwrap()
            })
        })
    }

    fn acts(&mut self, who: &str, reference: &str, plan: &Plan) -> Result<(), String> {
        let app = self.app.clone();
        let done = self.cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let what = (SHELL, reference, &ViewAct::Click);
                app.agent_acts(who, what, plan, window, cx)
            })
        });
        self.settle();
        done
    }

    /// The agent ticks `chore`, seen before it happens.
    fn ticks(&mut self, who: &str, chore: &'static str, name: &str) {
        let reference = self.reference("button", name);
        let before = self.log();
        let (plan, seen) = self.goes(who, &reference);
        self.settle();
        assert_eq!(seen.unwrap().try_recv(), Ok(true), "{name} is drawn");
        assert_eq!(self.log(), before, "nothing is done yet");
        let (list, row) = (self.bounds("chores"), self.bounds(chore));
        assert!(
            row.top() >= list.top() && row.bottom() <= list.bottom(),
            "{row:?} shows in {list:?}"
        );
        self.acts(who, &reference, &plan).unwrap();
        assert_eq!(self.log(), format!("{before}|{chore}"));
    }
}

#[gpui_kit::test]
fn an_agent_ticks_boxes_that_come_into_view_first(cx: &mut TestAppContext) {
    let mut window = open(cx, CHORES);
    assert!(!window.shows("agent-Pause"));
    window.ticks("ticks", "chore-1", "[ ] Chore 1");
    assert!(window.shows("agent-Pause"));
    window.ticks("ticks", "chore-25", "[ ] Chore 25");
    window.ticks("ticks", "chore-2", "[ ] Chore 2");
}

#[gpui_kit::test]
fn agents_in_one_view_have_pills_that_do_not_cover_each_other(cx: &mut TestAppContext) {
    let mut window = open(cx, CHORES);
    let who = ["beside-1", "beside-2", "beside-3"];
    for (who, chore) in who.into_iter().zip(["chore-1", "chore-2", "chore-3"]) {
        window.ticks(who, chore, &chore.replace("chore-", "[ ] Chore "));
    }
    let app = window.app.clone();
    let pills = window.cx.read_entity(&app, |app, _| app.presence.pills());
    assert_eq!(pills.len(), who.len());
    for (at, pill) in pills.iter().enumerate() {
        for other in &pills[at + 1..] {
            assert!(!pill.intersects(other), "{pill:?} and {other:?}");
        }
    }
    // Each has its own buttons, where it is drawn.
    let last = pills[2];
    window.click_at(point(last.right() - px(20.), last.center().y));
    assert!(may_act(who[2]).unwrap_err().contains("stopped"));
    assert!(may_act(who[0]).is_ok() && may_act(who[1]).is_ok());
}

#[cfg(feature = "chat")]
#[gpui_kit::test]
fn stopping_a_paused_helper_cancels_only_its_own_pointer(cx: &mut TestAppContext) {
    let mut window = open(cx, CHORES);
    let app = window.app.clone();
    let (tx, rx) = mpsc::channel();
    for (slot, name) in ["Review", "Tests"].into_iter().enumerate() {
        let who = format!("helper:{slot}:{name}:native-stop");
        let chore = if slot == 0 {
            "chore-1"
        } else {
            "chore-2"
        };
        window.ticks(&who, chore, &format!("[ ] Chore {}", slot + 1));
        let tx = tx.clone();
        window.cx.read_entity(&app, |app, _| {
            app.presence.on_stop(&who, move || tx.send(name).unwrap());
        });
    }
    let pills = window.cx.read_entity(&app, |app, _| app.presence.pills());
    let tests = pills[1];
    window.click_at(point(tests.right() - px(75.), tests.center().y));
    assert!(window.shows("agent-Resume"));
    assert!(rx.try_recv().is_err());
    window.click_at(point(tests.right() - px(20.), tests.center().y));
    assert_eq!(rx.try_recv().unwrap(), "Tests");
    assert!(rx.try_recv().is_err());
    assert!(!window.shows("agent-Allow"));
    assert!(window.shows("agent-Stop"));
    window.click("agent-Stop");
    assert_eq!(rx.try_recv().unwrap(), "Review");
    assert!(!window.shows("agent-Stop"));
}

#[gpui_kit::test]
fn a_row_of_a_list_comes_into_view_too(cx: &mut TestAppContext) {
    let mut window = open(cx, LISTED);
    window.ticks("listed", "chore-3", "[ ] Chore 3");
    // The last row built is below those that show.
    let app = window.app.clone();
    let name = window.cx.read_entity(&app, |app, cx| {
        let tree = app.read_view(SHELL, &|_| true, cx).unwrap();
        let mut rows = tree.nodes.iter().filter(|node| node.role == "button");
        rows.next_back().unwrap().name.clone()
    });
    let row: &'static str = Box::leak(name.replace("[ ] Chore ", "chore-").into_boxed_str());
    window.ticks("listed", row, &name);
}

#[gpui_kit::test]
fn the_user_clicking_there_pauses_the_agent_and_the_pill_lets_it_go_on(cx: &mut TestAppContext) {
    let mut window = open(cx, CHORES);
    window.ticks("pausing", "chore-1", "[ ] Chore 1");
    let next = window.reference("button", "[ ] Chore 2");
    let (plan, _) = window.goes("pausing", &next);
    window.settle();
    let own = window.bounds("chore-3").center();
    window.click_at(own);
    // It was let go on before the click, and still does nothing.
    let error = window.acts("pausing", &next, &plan).unwrap_err();
    assert!(error.contains("paused"), "{error}");
    // Their click does what it says, and the agent waits.
    assert!(window.log().ends_with("|chore-3"));
    assert!(window.shows("agent-Resume"));
    window.click("agent-Resume");
    assert!(may_act("pausing").is_ok());
    // Pressing the pill is no click in the view: it does not pause.
    assert!(window.shows("agent-Pause"));
    window.click("agent-Stop");
    let error = may_act("pausing").unwrap_err();
    assert!(error.contains("stopped"), "{error}");
    assert!(may_act("another").is_ok());
    window.click("agent-Allow");
    assert!(may_act("pausing").is_ok());
}

/// A call to a plugin's tool may have waited for the user's yes meanwhile.
#[gpui_kit::test]
fn a_stopped_agent_s_call_to_a_tool_is_refused_as_it_is_about_to_go(cx: &mut TestAppContext) {
    let mut window = open(cx, CHORES);
    let app = window.app.clone();
    let tool = AgentTool {
        name: "tidy".to_owned(),
        about: "Tidies.".to_owned(),
        takes: BTreeMap::new(),
        reads: false,
        asks: true,
        elsewhere: false,
    };
    let calling = || Caller {
        window: "calling".to_owned(),
        host: None,
    };
    let call = |window: &mut Window| {
        let called = window.cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.call_for_agent(calling(), ("gone", &tool), (Data::Nil, "c1"), true, cx)
            })
        });
        called.unwrap_err()
    };
    window.ticks("calling", "chore-1", "[ ] Chore 1");
    window.click("agent-Stop");
    assert!(call(&mut window).contains("stopped"));
    // Let go, it gets as far as the mod it names.
    window.click("agent-Allow");
    assert!(call(&mut window).contains("no mod named `gone`"));
}

#[gpui_kit::test]
fn one_held_in_a_window_since_closed_is_let_go_on_in_another(cx: &mut TestAppContext) {
    let mut window = open(cx, CHORES);
    let app = window.app.clone();
    let held = [
        ("agent-Stop", "agent-Allow", "chore-1", "[ ] Chore 1"),
        ("agent-Pause", "agent-Resume", "chore-2", "[ ] Chore 2"),
    ];
    for (hold, button, chore, name) in held {
        window.ticks("moved", chore, name);
        window.click(hold);
        assert!(still_may_act("moved").is_err());
        // Another window knows nothing of it, until the agent asks there.
        window.cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.presence = Presence::default();
                cx.notify();
            });
        });
        window.settle();
        assert!(!window.shows(button));
        for _ in 0..2 {
            window
                .cx
                .update(|_, cx| app.update(cx, |app, cx| app.agent_waits("moved", SHELL, cx)));
        }
        window.settle();
        window.click(button);
        assert!(still_may_act("moved").is_ok());
    }
}

#[gpui_kit::test]
fn an_act_on_a_view_that_changed_on_the_way_is_refused(cx: &mut TestAppContext) {
    let shell = r##"
return mod {
	agents = { view = true },
	init = function() return { log = "" } end,
	update = function(state, msg) logged(state, msg) end,
	view = function(state)
		return shell(state, ui.column {
			if state.log == "" then ui.button { "Archive", msg = "archive" } else ui.button { "Delete", msg = "delete" },
			ui.button { "Swap", msg = "swap" },
		})
	end,
}
"##;
    let mut window = open(cx, shell);
    let archive = window.reference("button", "Archive");
    let (plan, _) = window.goes("changed", &archive);
    let swap = window.reference("button", "Swap");
    window.act(&swap, ViewAct::Click);
    let error = window.acts("changed", &archive, &plan).unwrap_err();
    assert!(error.contains("the view changed"), "{error}");
    assert_eq!(window.log(), "|swap");
    // It does not look at work for good.
    let app = window.app.clone();
    let long = Duration::from_secs(5);
    window.cx.read_entity(&app, |app, _| {
        assert!(!app.presence.is_empty());
        app.presence.wait(long);
    });
    window.cx.executor().advance_clock(long);
    window.settle();
    let gone = window
        .cx
        .read_entity(&app, |app, _| app.presence.is_empty());
    assert!(gone, "its pointer stays");
}

/// Rows with a key of their own, a page key and a dialog's.
const KEYED: &str = r##"
return mod {
	agents = { view = true },
	keys = { right = "page" },
	init = function() return { log = "", open = false } end,
	update = function(state, msg)
		if msg == "open" then state.open = true elseif msg == "close" then state.open = false end
		logged(state, msg)
	end,
	view = function(state)
		return shell(state, ui.column { class = "chores",
			ui.row { class = "chore-1", height = 30, msg = "chore-1", ui.text "Tick" },
			ui.row { class = "open", height = 30, msg = "open", ui.text "Open" },
			ui.column { class = "deck", height = 60, keys = { j = "next" }, ui.text "Deck" },
			ui.overlay { open = state.open, width = 200, height = 60, dismiss = "close", keys = { left = "inside" }, content = ui.text "Dialog" },
		})
	end,
}
"##;

#[gpui_kit::test]
fn a_key_the_view_takes_pauses_the_agent_there(cx: &mut TestAppContext) {
    let mut window = open(cx, KEYED);
    // By the page's shortcut, with the keyboard nowhere in particular.
    window.ticks("keyed-page", "chore-1", "Tick");
    window.keys("right");
    assert!(window.log().ends_with("|page"));
    assert!(window.shows("agent-Resume"));
    window.click("agent-Resume");
    assert!(may_act("keyed-page").is_ok());

    // By a row that has the keyboard.
    window.click("deck");
    window.click("agent-Resume");
    window.keys("j");
    assert!(window.log().ends_with("|next"));
    assert!(window.shows("agent-Resume"));
    window.click("agent-Resume");

    // By a dialog over it.
    window.click("open");
    window.click("agent-Resume");
    window.keys("left");
    assert!(window.log().ends_with("|inside"));
    assert!(window.shows("agent-Resume"));
}

#[gpui_kit::test]
fn a_key_nothing_takes_leaves_the_agent_at_work(cx: &mut TestAppContext) {
    let mut window = open(cx, KEYED);
    window.ticks("keyed-none", "chore-1", "Tick");
    window.keys("q");
    assert!(may_act("keyed-none").is_ok());
}

#[gpui_kit::test]
fn a_question_about_a_secret_field_does_not_show_it(cx: &mut TestAppContext) {
    let shell = r##"
return mod {
	agents = { view = true },
	init = function() return { log = "" } end,
	update = function(state, msg) logged(state, "sent") end,
	view = function(state)
		return shell(state, ui.column {
			ui.input { id = "token", placeholder = "Token", value = "hunter2", secret = true, submit = "save" },
			ui.input { id = "name", placeholder = "Name", value = "Ana", submit = "save" },
			ui.button { "Save", msg = "save", asks = "Save it?" },
		})
	end,
}
"##;
    let mut window = open(cx, shell);
    for (name, shown) in [("Token", "(hidden)"), ("Name", "Ana")] {
        let field = window.reference("textbox", name);
        let app = window.app.clone();
        let enter = ViewAct::Press("enter".into());
        let plan = window
            .cx
            .update(|_, cx| app.update(cx, |app, cx| app.agent_plan(SHELL, &field, &enter, cx)));
        let plan = plan.unwrap();
        assert_eq!(plan.asks.as_deref(), Some("Save it?"));
        assert_eq!(plan.shown(Some("enter")), Some(shown));
    }
}

/// Hears a tool's call as Simple's shell does.
const TOOLED: &str = r##"
return mod {
	agents = { tools = { { name = "note", about = "Shows a note." } } },
	init = function() return { log = "" } end,
	update = function(state, msg) logged(state, `{msg.tool} by {msg.by}`) end,
	view = function(state) return shell(state, ui.text "Notes") end,
}
"##;

#[gpui_kit::test]
fn the_shell_hears_whose_agent_calls_its_tool(cx: &mut TestAppContext) {
    let mut window = open(cx, TOOLED);
    let app = window.app.clone();
    window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let tool = app.agent_tool(SHELL, "note").unwrap();
            let call = (Data::Nil, "c1");
            let caller = Caller {
                window: "window-3".to_owned(),
                host: None,
            };
            app.call_for_agent(caller, (SHELL, &tool), call, false, cx)
                .unwrap();
        });
    });
    window.settle();
    assert!(
        window.log().ends_with("note by window-3"),
        "{}",
        window.log()
    );
}

#[gpui_kit::test]
fn an_agent_points_at_a_control_until_the_user_presses(cx: &mut TestAppContext) {
    let mut window = open(cx, CHORES);
    let app = window.app.clone();
    let points = |window: &mut Window<'_>, name: &str, says: Option<&str>| {
        let reference = window.reference("button", name);
        let seen = window.cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.agent_points("points", (SHELL, &reference), says, cx)
                    .unwrap()
            })
        });
        window.settle();
        assert_eq!(seen.unwrap().try_recv(), Ok(true), "{name} is drawn");
    };
    let before = window.log();
    points(&mut window, "[ ] Chore 25", Some("This one"));
    let pointed = |window: &mut Window<'_>| {
        let app = window.app.clone();
        window.cx.read_entity(&app, |app, _| app.presence.pointed())
    };
    let row = window.bounds("chore-25");
    let shown = pointed(&mut window);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].1.as_deref(), Some("This one"));
    assert!(shown[0].0.unwrap().intersects(&row), "{shown:?} at {row:?}");
    assert!(!window.shows("agent-Pause"), "there is nothing to pause");
    // The next step moves on from there, and nothing was ever clicked.
    points(&mut window, "[ ] Chore 24", None);
    assert_eq!(pointed(&mut window).len(), 1);
    assert_eq!(window.log(), before);
    // The press is the user's own, and pauses nobody.
    window.click("chore-24");
    assert_eq!(window.log(), format!("{before}|chore-24"));
    assert!(pointed(&mut window).is_empty());
    assert!(may_act("points").is_ok());
}

#[gpui_kit::test]
fn a_glow_goes_with_its_control_and_not_to_another(cx: &mut TestAppContext) {
    let mut window = open(cx, CHORES);
    let app = window.app.clone();
    let reference = window.reference("button", "[ ] Chore 25");
    window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.agent_points("scrolled", (SHELL, &reference), None, cx)
                .unwrap()
        })
    });
    window.settle();
    let glows = |window: &mut Window<'_>| {
        let pointed = (window.cx).read_entity(&app, |app, _| app.presence.pointed());
        pointed.first().and_then(|(at, _)| *at)
    };
    let before = window.bounds("chore-25");
    assert!(glows(&mut window).unwrap().intersects(&before));

    window.wheel("chore-25", 20.);
    let after = window.bounds("chore-25");
    assert_ne!(before.top(), after.top(), "it scrolled");
    let glow = glows(&mut window).unwrap();
    assert!(
        (glow.top() - after.top()).abs() < px(1.),
        "{glow:?} {after:?}"
    );

    // Out of view it glows no more, nor when it is back.
    window.wheel("chore-24", -10_000.);
    assert_eq!(glows(&mut window), None);
    assert!((window.cx).read_entity(&app, |app, _| app.presence.is_empty()));
}

#[gpui_kit::test]
fn a_press_on_nothing_draws_the_glow_away(cx: &mut TestAppContext) {
    let mut window = open(cx, CHORES);
    let app = window.app.clone();
    let reference = window.reference("button", "[ ] Chore 25");
    window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.agent_points("dismissed", (SHELL, &reference), None, cx)
                .unwrap()
        })
    });
    window.settle();
    let told = std::rc::Rc::new(std::cell::Cell::new(0));
    let hears = told.clone();
    let _heard =
        (window.cx).update(|_, cx| cx.observe(&app, move |_, _| hears.set(hears.get() + 1)));
    let mut press = || {
        told.set(0);
        window.cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.agents_pressed(&gpui_kit::MouseDownEvent::default(), window, cx);
            });
        });
        window.cx.run_until_parked();
        told.get()
    };
    assert_eq!(press(), 1, "the window draws without it");
    assert_eq!(press(), 0, "with none left there is nothing to draw");
    assert!((window.cx).read_entity(&app, |app, _| app.presence.is_empty()));
}

/// A shell the user is asked about, with a way around that is free.
const AROUND: &str = r##"
return mod {
	guarded = true,
	agents = { view = "ask" },
	init = function() return { log = "" } end,
	update = function(state, msg) logged(state, msg) end,
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "writing", height = 30, msg = "writing", asks = false, ui.text "Writing" },
			ui.row { class = "allow", height = 30, msg = "allow", ui.text "Allow" },
			ui.row { class = "other", height = 30, msg = "other", ui.text "Other" },
		})
	end,
}
"##;

#[gpui_kit::test]
fn in_the_shell_the_user_works_on_beside_an_agent(cx: &mut TestAppContext) {
    let mut window = open(cx, AROUND);
    let allow = window.reference("button", "Allow");
    let (plan, _) = window.goes("around", &allow);
    assert!(plan.asks.unwrap().contains("Allow"));
    let writing = window.reference("button", "Writing");
    let (plan, _) = window.goes("around", &writing);
    assert_eq!(plan.asks, None);
    window.settle();
    window.acts("around", &writing, &plan).unwrap();
    assert!(window.log().ends_with("writing"));
    window.click("other");
    assert!(
        may_act("around").is_ok(),
        "elsewhere is the user's own work"
    );
    window.click("writing");
    assert!(still_may_act("around").unwrap_err().contains("paused"));
}
