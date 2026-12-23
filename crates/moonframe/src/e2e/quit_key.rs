//! Ctrl-Q quits on Linux, but not from a terminal, whose shell gets it.

use {
    super::*,
    std::{
        cell::Cell,
        rc::Rc,
        time::{Duration, Instant},
    },
};

const PAGE: &str = r##"
return mod {
	init = function()
		return { log = "" }
	end,
	update = function() end,
	view = function(state)
		return shell(state, ui.column { grow = true,
			ui.column { class = "field", ui.input { id = "words" } },
			ui.column { class = "term", grow = true,
				ui.terminal { id = "keys", backend = "pty", engine = "alacritty", cwd = "/" },
			},
		})
	end,
}
"##;

#[gpui_kit::test]
fn ctrl_q_quits_but_not_from_a_terminal(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let quits = Rc::new(Cell::new(0));
    let heard = quits.clone();
    cx.update(|cx| {
        cx.on_action(move |_: &crate::actions::Quit, _| heard.set(heard.get() + 1));
    });
    let mut window = open(cx, PAGE);
    let app = window.app.clone();
    let deadline = Instant::now() + Duration::from_secs(10);
    while window
        .cx
        .read_entity(&app, |app, _| app.terminals.inspect("shell/keys"))
        .is_none_or(|(_, screen, ..)| screen.is_none())
    {
        assert!(Instant::now() < deadline, "the terminal did not open");
        std::thread::sleep(Duration::from_millis(50));
        window.settle();
    }
    window.click("term");
    window.keys("ctrl-q");
    assert_eq!(quits.get(), 0, "the terminal's shell gets it");
    window.click("field");
    window.keys("ctrl-q");
    assert_eq!(quits.get(), 1);
}
