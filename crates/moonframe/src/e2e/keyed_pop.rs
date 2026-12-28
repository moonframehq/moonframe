//! A keyed child with a `pop` transition opens its room in the first half
//! of the move, keeps its own size and its middle meanwhile, and gives the
//! room back once it goes.

use super::*;

fn bar(transition: &str) -> String {
    format!(
        r##"
return mod {{
	init = function() return {{ log = "", on = false }} end,
	update = function(state, msg)
		if msg == "toggle" then state.on = not state.on end
	end,
	styles = {{ [".pops"] = {{ transition = "{transition}" }} }},
	view = function(state)
		return shell(state, ui.column {{
			ui.row {{ class = "toggle", msg = "toggle", ui.text {{ "Toggle" }} }},
			ui.row {{ gap = "none",
				ui.row {{ key = "seat", width = 0 }},
				state.on and ui.row {{ key = "icon", class = "pops", gap = "none", shrink = false,
					ui.row {{ class = "button", width = 40, height = 40, ui.icon {{ name = "brain" }} }} }},
				ui.row {{ class = "next", width = 10, height = 40 }},
			}},
		}})
	end,
}}
"##
    )
}

fn settle(window: &mut Window) {
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(25));
        window.settle();
    }
}

#[gpui_kit::test]
fn a_child_that_pops_has_its_size_from_the_start(cx: &mut TestAppContext) {
    let mut window = open(cx, &bar("pop 10s linear"));
    let start = window.bounds("next").left();
    window.click("toggle");
    std::thread::sleep(std::time::Duration::from_millis(300));
    window.settle();
    // Barely under way: little room yet, and the button whole over it.
    let next = window.bounds("next").left();
    assert!(next > start && next < start + px(10.), "{next} {start}");
    // Its edges snap to half pixels as it moves, so it may measure one less.
    let width = window.bounds("button").size.width;
    assert!((width - px(40.)).abs() <= px(0.5), "{width}");
    let middle = window.bounds("button").center().x;
    let room = (start + next) / 2.;
    assert!((middle - room).abs() < px(1.), "{middle} {room}");
}

#[gpui_kit::test]
fn it_settles_in_its_room_and_gives_it_back(cx: &mut TestAppContext) {
    let mut window = open(cx, &bar("pop 120ms cubic-bezier(0.3, 1.5, 0.6, 1)"));
    let start = window.bounds("next").left();
    window.click("toggle");
    settle(&mut window);
    assert_eq!(window.bounds("button").left(), start);
    assert_eq!(window.bounds("next").left(), start + px(40.));
    window.click("toggle");
    settle(&mut window);
    assert!(!window.shows("button"));
    assert_eq!(window.bounds("next").left(), start);
}

/// A dot over a keyed child, there before it, grows once its delay is over.
#[gpui_kit::test]
fn a_dot_that_waits_for_the_pop_grows_after_it(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r##"
return mod {
	init = function() return { log = "", on = false } end,
	update = function(state, msg)
		if msg == "toggle" then state.on = not state.on end
	end,
	styles = {
		[".pops"] = { transition = "pop 200ms" },
		[".dot"] = { width = 8, height = 8, transition = "100ms cubic-bezier(0.3, 1.6, 0.6, 1) 400ms" },
		[".dot:none"] = { width = 0, height = 0, transition = "160ms ease-in" },
	},
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "toggle", msg = "toggle", ui.text { "Toggle" } },
			ui.row { gap = "none",
				ui.row { key = "seat", width = 0 },
				state.on and ui.row { key = "icon", class = "pops", ui.icon { name = "brain" } },
				ui.row { key = "news", width = 0, height = 26,
					ui.row { width = 8, height = 8, align = "center", justify = "center", float = { top = 2, right = 2 },
						ui.row { class = "dot", state = if state.on then "new" else "none" } } },
			},
		})
	end,
}
"##,
    );
    let width = |window: &mut Window| window.bounds("dot").size.width;
    window.settle();
    assert_eq!(width(&mut window), px(0.));
    window.click("toggle");
    window.settle();
    assert_eq!(width(&mut window), px(0.), "it waits");
    settle(&mut window);
    settle(&mut window);
    assert_eq!(width(&mut window), px(8.));
}
