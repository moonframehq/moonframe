//! Modifier-gated `carry_on = "cmd"` + `app.modifiers` + `carry_end`:
//! unmodified drags pass through to inner controls, holding Cmd arms the
//! whole-pane drag shield and updates `app.modifiers`, dragging onto another
//! pane delivers `accept` (with `cmd = true`) and `carry_end` (`drop`), and
//! dropping outside or cancelling with Escape reports `outside` / `cancel`.

use {
    super::*,
    gpui_kit::{ModifiersChangedEvent, MouseButton},
};

const PANES: &str = r##"
return mod {
	init = function()
		return { log = "" }
	end,
	update = function(state, msg)
		if type(msg) == "table" then
			if msg.kind == "inner" and msg.phase == "down" then
				logged(state, "inner-down")
			elseif msg.kind == "drop" and msg.phase == "drop" then
				logged(state, "drop:" .. msg.carry.pane .. "->" .. msg.target .. ":" .. tostring(msg.cmd == true))
			elseif msg.kind == "end" then
				logged(state, "end:" .. msg.phase .. ":" .. msg.carry.pane)
			end
		end
	end,
	view = function(state, app)
		local mod_tag = if app.modifiers.cmd then "cmd-held" else "cmd-free"
		return shell(state, ui.column { grow = true, gap = "normal",
			ui.row { class = mod_tag, ui.text { mod_tag } },
			ui.row { gap = "large",
				ui.column {
					class = "pane-a",
					width = 200,
					height = 140,
					carry = { pane = "a" },
					carry_on = "cmd",
					carry_label = "Pane A",
					carry_end = { kind = "end" },
					accept = { kind = "drop", target = "a" },
					ui.column {
						class = "inner-a",
						grow = true,
						pointer = { kind = "inner" },
						ui.text { "terminal body" },
					},
				},
				ui.column {
					class = "pane-b",
					width = 200,
					height = 140,
					carry = { pane = "b" },
					carry_on = "cmd",
					carry_label = "Pane B",
					carry_end = { kind = "end" },
					accept = { kind = "drop", target = "b" },
					ui.text { "pane b" },
				},
			},
			ui.column { class = "void", width = 200, height = 80, ui.text { "outside" } },
		})
	end,
}
"##;

impl Window<'_> {
    fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.cx.simulate_event(ModifiersChangedEvent {
            modifiers,
            capslock: Default::default(),
        });
        self.settle();
    }

    fn drag_with(&mut self, from: Point<Pixels>, to: Point<Pixels>, modifiers: Modifiers) {
        self.cx.simulate_mouse_move(from, None, modifiers);
        self.cx
            .simulate_mouse_down(from, MouseButton::Left, modifiers);
        self.settle();
        let mid = point((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
        self.cx
            .simulate_mouse_move(mid, Some(MouseButton::Left), modifiers);
        self.settle();
        self.cx
            .simulate_mouse_move(to, Some(MouseButton::Left), modifiers);
        self.settle();
        self.cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
        self.settle();
    }
}

#[gpui_kit::test]
fn cmd_gates_pane_carry_without_blocking_unmodified_inner_drags(cx: &mut TestAppContext) {
    let mut window = open(cx, PANES);
    assert!(window.shows("cmd-free"));

    let inner = window.bounds("inner-a").center();
    let pane_b = window.bounds("pane-b").center();
    let void = window.bounds("void").center();

    // Without Cmd, dragging over pane-a reaches inner-a and does not lift pane-a.
    window.drag_with(inner, pane_b, Modifiers::none());
    assert_eq!(window.log(), "|inner-down");

    // Holding Cmd updates `app.modifiers.cmd` and arms the capture shield.
    window.set_modifiers(Modifiers::command());
    assert!(window.shows("cmd-held"));

    // Cmd-dragging from inside inner-a to pane-b skips inner-a, delivers drop
    // (with cmd=true) to pane-b, and fires carry_end with phase="drop".
    window.drag_with(inner, pane_b, Modifiers::command());
    assert_eq!(window.log(), "|inner-down|drop:a->b:true|end:drop:a");

    // Dropping outside every `accept` target fires carry_end with phase="outside".
    window.drag_with(inner, void, Modifiers::command());
    assert_eq!(
        window.log(),
        "|inner-down|drop:a->b:true|end:drop:a|end:outside:a"
    );

    // Pressing Escape mid-drag cancels and fires carry_end with phase="cancel".
    let mid = point((inner.x + pane_b.x) * 0.5, (inner.y + pane_b.y) * 0.5);
    window
        .cx
        .simulate_mouse_move(inner, None, Modifiers::command());
    window
        .cx
        .simulate_mouse_down(inner, MouseButton::Left, Modifiers::command());
    window.settle();
    window
        .cx
        .simulate_mouse_move(mid, Some(MouseButton::Left), Modifiers::command());
    window.settle();
    window.keys("escape");
    window
        .cx
        .simulate_mouse_up(mid, MouseButton::Left, Modifiers::command());
    window.settle();
    assert_eq!(
        window.log(),
        "|inner-down|drop:a->b:true|end:drop:a|end:outside:a|end:cancel:a"
    );

    // Releasing Cmd restores `app.modifiers.cmd = false`.
    window.set_modifiers(Modifiers::none());
    assert!(window.shows("cmd-free"));
}
