//! A terminal in an overlay has the command it was given typed, runs it only
//! as the user presses Return, and one behind the overlay hears no key.

use {
    super::*,
    moonframe_core::Data,
    std::time::{Duration, Instant},
};

const PAGE: &str = r##"
local run_command = use "run-command"
return mod {
	init = function() return { open = false, log = "" } end,
	update = function(state, msg)
		if type(msg) == "table" then
			state.ran = if msg.event == "started" then "running" elseif msg.event == "finished" then "done" else state.ran
			return state
		end
		state.open = msg == "open"
		return state
	end,
	view = function(state)
		return shell(state, ui.column { grow = true,
			ui.column { class = "open", ui.button { "Install", msg = "open" } },
			ui.column { class = "behind", grow = true,
				ui.terminal { id = "behind", backend = "pty", cwd = "/" },
			},
			run_command {
				id = "typed", open = state.open, title = "Try", command = "echo ran-$((40 + 2))",
				state = state.ran, dismiss = "close", shell = { ran = true },
			},
		})
	end,
}
"##;

/// Waits until terminal `id` shows what `seen` looks for.
fn wait(window: &mut Window<'_>, id: &str, seen: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        window.settle();
        let text = screen(window, id);
        if seen(&text) {
            return text;
        }
        assert!(Instant::now() < deadline, "{id} shows: {text}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits as someone reading the command does.
fn seen() {
    std::thread::sleep(Duration::from_secs(1));
}

fn screen(window: &mut Window<'_>, id: &str) -> String {
    let app = window.app.clone();
    window
        .cx
        .read_entity(&app, |app, _| app.terminals.inspect(&format!("shell/{id}")))
        .and_then(|(_, screen, ..)| screen)
        .map(|screen| screen.cells.iter().map(|cell| cell.ch).collect())
        .unwrap_or_default()
}

#[gpui_kit::test]
fn a_typed_command_runs_as_the_user_presses_return(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    moonframe_providers::offers::offer("echo ran-$((40 + 2))");
    let mut window = open(cx, PAGE);
    wait(&mut window, "behind", |text| !text.trim().is_empty());
    window.click("open");
    wait(&mut window, "typed", |text| text.contains("echo ran-$((40"));
    // Someone still typing as it appears runs nothing, and leaves nothing.
    window.keys("z enter");
    std::thread::sleep(Duration::from_millis(300));
    window.settle();
    window.keys("enter");
    let text = screen(&mut window, "typed");
    assert!(!text.contains("ran-42") && !text.contains("2))z"), "{text}");
    // Once seen, it has the keyboard: no click first.
    seen();
    window.keys("enter");
    wait(&mut window, "typed", |text| text.contains("ran-42"));
    // One behind, given the keyboard, stays deaf while the overlay is open.
    let app = window.app.clone();
    window.cx.update(|w, cx| {
        let focus = app.read(cx).terminals.focus_of("shell/behind");
        focus.expect("it is open").focus(w, cx);
    });
    window.keys("z q z q");
    std::thread::sleep(Duration::from_millis(300));
    window.settle();
    assert!(!screen(&mut window, "behind").contains("zqzq"));
    // Close puts it away, and the window behind is clicked again.
    assert!(window.shows("run-command-close"));
    window.click("run-command-close");
    gone(&mut window);
}

/// Waits out the overlay's leaving.
fn gone(window: &mut Window<'_>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while window.shows("run-command-close") {
        assert!(Instant::now() < deadline, "the overlay is still there");
        std::thread::sleep(Duration::from_millis(50));
        window.settle();
    }
}

/// Only what a native provider offers is typed: a mod's own words start no
/// shell at all.
#[gpui_kit::test]
fn a_command_nobody_offers_starts_no_shell(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let page = PAGE.replace("40 + 2", "40 + 3");
    let mut window = open(cx, &page);
    window.click("open");
    std::thread::sleep(Duration::from_millis(500));
    window.settle();
    assert!(window.shows("run-command-close"));
    let app = window.app.clone();
    let there = window.cx.read_entity(&app, |app, _| {
        app.terminals.inspect("shell/typed").is_some()
    });
    assert!(!there);
}

const CLIP: &str = r##"
local clip_editor = use "clip-editor"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		return shell(state, clip_editor { id = "one", path = "/a.mp4", title = "A" })
	end,
}
"##;

/// The media provider's word on the player: `state`, and what installs it.
fn media(window: &mut Window<'_>, state: &str) {
    let text = |key: &str, value: &str| (key.to_owned(), Data::from(value));
    let install = Data::map([text("command", "false")]);
    let data = Data::map([text("state", state), ("install".to_owned(), install)]);
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.published("media", data, cx));
    window.settle();
}

#[gpui_kit::test]
fn a_failed_install_closes_while_the_player_is_tried_again(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    moonframe_providers::offers::offer("false");
    let mut window = open(cx, CLIP);
    media(&mut window, "missing");
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        let at = "shell/clip-editor#one";
        app.workspace.send(at, at, "install".into());
        cx.notify();
    });
    window.settle();
    let id = "clip-editor#one/ffmpeg-1";
    wait(&mut window, id, |text| text.contains("false"));
    seen();
    window.keys("enter");
    std::thread::sleep(Duration::from_millis(300));
    window.settle();
    window.click("run-command-close");
    media(&mut window, "starting");
    media(&mut window, "missing");
    gone(&mut window);
}
