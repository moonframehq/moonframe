//! `app:window` with an `id`: a mounted copy of a mod in a window of its own.
//! Its opener hears the user close it; it goes with the main window, unheard,
//! so what is kept says it was open.

use {super::*, moonframe_core::Data};

const SHELL: &str = r##"
return mod {
	init = function() return { log = "", here = false, again = false } end,
	update = function(state, msg)
		if msg == "out" then
			return state, { { to = "app:window", msg = { open = "site", id = "page", title = "Page", closed = "page closed" } } }
		elseif msg == "back" then
			return state, { { to = "app:window", msg = { close = "site", id = "page" } } }
		end
		if msg == "loop" then
			state.again = true
			return
		end
		logged(state, msg)
		state.here = msg == "page closed"
		if state.again then
			return state, { { to = "app:window", msg = { open = "site", id = "other" } } }
		end
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "out", msg = "out", ui.text "Out" },
			ui.row { class = "back", msg = "back", ui.text "Back" },
			ui.row { class = "loop", msg = "loop", ui.text "Loop" },
			state.here and ui.mount { "site", id = "page" },
		})
	end,
}
"##;

const SITE: &str = r#"
return mod {
	init = function(previous)
		local state = previous or { n = 0, starts = 0 }
		state.starts += 1
		return state
	end,
	update = function(state) state.n += 1 end,
	view = function(state) return ui.text(`count {state.n} starts {state.starts}`) end,
}
"#;

const PAGE: &str = "site#page";

fn open_with_site(cx: &mut TestAppContext) -> Window<'_> {
    let dir = folder(SHELL);
    let site = dir.path().join("mods/site");
    std::fs::create_dir_all(&site).unwrap();
    std::fs::write(site.join("main.luau"), SITE).unwrap();
    open_in(cx, dir)
}

/// The copy's window, while it is open.
fn page(window: &mut Window<'_>) -> Option<gpui_kit::AnyWindowHandle> {
    let app = window.app.clone();
    let handle = app.read_with(window.cx, |app, _| app.mod_window_handle(PAGE))?;
    window.cx.update(|_, cx| {
        cx.windows()
            .into_iter()
            .find(|open| open.window_id() == handle.window_id())
    })
}

fn count(window: &mut Window<'_>) -> String {
    let app = window.app.clone();
    app.read_with(window.cx, |app, _| {
        let slot = app.workspace.slot(PAGE).expect("the copy runs");
        format!("{:?}", slot.view())
    })
}

#[gpui_kit::test]
fn a_copy_runs_in_its_window_and_its_opener_hears_it_close(cx: &mut TestAppContext) {
    let mut window = open_with_site(cx);
    window.click("out");
    let handle = page(&mut window).expect("the window opened");
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.deliver(PAGE, Data::from("more"), cx)
    });
    window.settle();
    assert!(count(&mut window).contains("count 1"));
    // Asked again it is raised, not opened twice.
    window.click("out");
    assert_eq!(page(&mut window), Some(handle));
    window
        .cx
        .update(|_, cx| handle.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    window.settle();
    assert!(page(&mut window).is_none());
    assert_eq!(window.log(), "|page closed");
    // The view its opener put back is the same one, not started again.
    assert!(count(&mut window).contains("count 1 starts 1"));
    window.click("out");
    assert!(page(&mut window).is_some());
    window.click("back");
    assert!(page(&mut window).is_none());
    assert_eq!(window.log(), "|page closed|page closed");
}

#[gpui_kit::test]
fn escape_leaves_a_copys_window_open(cx: &mut TestAppContext) {
    let mut window = open_with_site(cx);
    window.click("out");
    let handle = page(&mut window).expect("the window opened");
    window
        .cx
        .update(|_, cx| {
            handle.update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(crate::actions::Dismiss), cx)
            })
        })
        .unwrap();
    window.settle();
    assert!(page(&mut window).is_some());
}

#[gpui_kit::test]
fn it_closes_with_the_main_window_unheard(cx: &mut TestAppContext) {
    let mut window = open_with_site(cx);
    window.click("out");
    assert!(page(&mut window).is_some());
    let app = window.app.clone();
    window.cx.update(|window, _| window.remove_window());
    window.cx.run_until_parked();
    let cx = window.cx.cx.clone();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    let kept = app.read_with(&cx, |app, _| {
        format!("{:?}", app.workspace.slot("shell").unwrap().view())
    });
    assert!(!kept.contains("page closed"), "{kept}");
}

#[gpui_kit::test]
fn one_refused_as_another_closes_keeps_no_copy(cx: &mut TestAppContext) {
    let mut window = open_with_site(cx);
    window.click("out");
    window.click("loop");
    window.click("back");
    assert_eq!(window.log(), "|page closed");
    let app = window.app.clone();
    app.read_with(window.cx, |app, _| {
        assert_eq!(app.workspace.window_panes().count(), 0);
        assert!(app.workspace.slot("site#other").is_none());
    });
}
