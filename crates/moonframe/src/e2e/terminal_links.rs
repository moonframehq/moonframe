//! A click on an address a terminal shows opens it.

use {super::*, std::time::Duration};

const TERMINAL: &str = r##"
return mod {
	init = function()
		return { log = "" }
	end,
	update = function() end,
	view = function(state)
		return shell(state, ui.column {
			class = "term",
			grow = true,
			ui.terminal { id = "links", backend = BACKEND, engine = "alacritty", cwd = "/" },
		})
	end,
}
"##;

/// Prints `command`'s output on a fresh screen in a terminal on `backend`
/// and clicks down the first column until something opens.
fn clicked_open(cx: &mut TestAppContext, backend: &str, command: &str) -> Option<String> {
    cx.executor().allow_parking();
    let main = format!("local BACKEND = \"{backend}\"\n{TERMINAL}");
    let mut window = open(cx, &main);
    let frame = window.bounds("term");
    // Let the shell start, then print an address on a fresh screen.
    std::thread::sleep(Duration::from_secs(2));
    window.settle();
    window.click_at(frame.origin + point(px(40.), px(40.)));
    window.typed(&format!("clear; {command}"));
    window.keys("enter");
    let mut opened = None;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(250));
        window.settle();
        for y in (4..120).step_by(4) {
            window.click_at(frame.origin + point(px(30.), px(y as f32)));
            if let Some(url) = window.cx.opened_url() {
                opened = Some(url);
                break;
            }
        }
        if opened.is_some() {
            break;
        }
    }
    opened
}

#[gpui_kit::test]
fn a_click_on_an_address_in_a_terminal_opens_it(cx: &mut TestAppContext) {
    assert_eq!(
        clicked_open(cx, "pty", "echo https://example.com/abc").as_deref(),
        Some("https://example.com/abc")
    );
}

#[gpui_kit::test]
fn a_click_on_a_hidden_link_through_herdr_core_opens_it(cx: &mut TestAppContext) {
    let printed = r"printf '\033]8;;https://example.com/mr/1939\033\\!1939 MR\033]8;;\033\\\n'";
    assert_eq!(
        clicked_open(cx, "herdr-core", printed).as_deref(),
        Some("https://example.com/mr/1939")
    );
}
