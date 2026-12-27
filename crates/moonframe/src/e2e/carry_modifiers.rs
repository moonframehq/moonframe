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

    pub(super) fn drag_with(
        &mut self,
        from: Point<Pixels>,
        to: Point<Pixels>,
        modifiers: Modifiers,
    ) {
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

#[gpui_kit::test]
fn cmd_modifiers_keep_working_after_window_blur(cx: &mut TestAppContext) {
    let mut window = open(cx, PANES);
    assert!(window.shows("cmd-free"));

    // Clicking non-focusable chrome (buttons, headers, tabs, dividers) blurs
    // the focused element. MainWindow restores its root focus handle so
    // `on_modifiers_changed` still arms and disarms `carry_on`.
    window.cx.update(|w, cx| w.blur(cx));
    window.settle();

    window.set_modifiers(Modifiers::command());
    assert!(window.shows("cmd-held"));

    let inner = window.bounds("inner-a").center();
    let pane_b = window.bounds("pane-b").center();
    window.drag_with(inner, pane_b, Modifiers::command());
    assert_eq!(window.log(), "|drop:a->b:true|end:drop:a");

    window.set_modifiers(Modifiers::none());
    assert!(window.shows("cmd-free"));
}

const INPUT_PANES: &str = r##"
return mod {
	init = function() return { log = "", value = "" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.kind == "edit" then
			state.value = msg.value or ""
		end
	end,
	view = function(state, app)
		local mod_tag = if app.modifiers.cmd then "cmd-held" else "cmd-free"
		return shell(state, ui.column { grow = true, gap = "normal",
			ui.row { class = mod_tag, ui.text { mod_tag } },
			ui.column {
				class = "pane-input",
				width = 240,
				height = 80,
				carry = { pane = "a" },
				carry_on = "cmd",
				ui.input { id = "field", value = state.value, change = { kind = "edit" } },
			},
		})
	end,
}
"##;

#[gpui_kit::test]
fn bare_modifier_release_is_never_swallowed_by_keystroke_interceptors(cx: &mut TestAppContext) {
    let mut window = open(cx, INPUT_PANES);
    assert!(window.shows("cmd-free"));

    // Focus the text input inside a `carry_on` pane.
    let field = window.bounds("pane-input").center();
    window
        .cx
        .simulate_mouse_move(field, None, Modifiers::none());
    window
        .cx
        .simulate_mouse_down(field, MouseButton::Left, Modifiers::none());
    window
        .cx
        .simulate_mouse_up(field, MouseButton::Left, Modifiers::none());
    window.settle();

    // Pressing and releasing Cmd alone synthesizes a bare `"platform"`
    // keystroke before `dispatch_modifiers_changed_event`; interceptors must
    // let it pass so `app.modifiers.cmd` returns to false.
    window.set_modifiers(Modifiers::command());
    assert!(window.shows("cmd-held"));
    window.set_modifiers(Modifiers::none());
    assert!(window.shows("cmd-free"));

    // Directly verify `terminal_keystroke` never swallows bare modifier keys.
    #[cfg(feature = "terminal")]
    {
        let app = window.app.clone();
        window.cx.update(|w, cx| {
            app.update(cx, |app, cx| {
                for key in ["platform", "shift", "control", "alt", "function"] {
                    let ks = gpui_kit::Keystroke {
                        key: key.to_owned(),
                        key_char: None,
                        modifiers: Modifiers::none(),
                    };
                    assert!(
                        !app.terminal_keystroke(&ks, 0, w, cx),
                        "terminal_keystroke must not swallow bare modifier `{key}`"
                    );
                }
            });
        });
    }
}

const TITLEBAR_TAB: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.kind == "drop" and msg.phase == "drop" then
			logged(state, "tab:" .. msg.carry.tab)
		end
	end,
	view = function(state)
		return shell(state, ui.column { grow = true, gap = "normal",
			ui.row {
				drag = true,
				height = 40,
				align = "center",
				ui.row {
					class = "tab-active",
					width = 120,
					height = 30,
					carry = { tab = "t1" },
					carry_label = "Tab 1",
					ui.text { "Tab 1" },
				},
			},
			ui.column {
				class = "workspace",
				grow = true,
				accept = { kind = "drop" },
				ui.text { "workspace" },
			},
		})
	end,
}
"##;

#[gpui_kit::test]
fn carrying_a_tab_inside_a_drag_titlebar_lifts_it_onto_the_workspace(cx: &mut TestAppContext) {
    let mut window = open(cx, TITLEBAR_TAB);
    let tab = window.bounds("tab-active").center();
    let workspace = window.bounds("workspace").center();
    window.drag_with(tab, workspace, Modifiers::none());
    assert_eq!(window.log(), "|tab:t1");
}

const PLAIN_CARRY_GRID: &str = r##"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		return shell(state, ui.row { grow = true, gap = "small",
			ui.column { grow = true, carry = { pane = "p1" }, accept = { kind = "drop", target = "p1" }, ui.text { "pane 1" } },
			ui.column { grow = true, carry = { pane = "p2" }, accept = { kind = "drop", target = "p2" }, ui.text { "pane 2" } },
			ui.column { grow = true, carry = { pane = "p3" }, accept = { kind = "drop", target = "p3" }, ui.text { "pane 3" } },
			ui.column { grow = true, carry = { pane = "p4" }, accept = { kind = "drop", target = "p4" }, ui.text { "pane 4" } },
		})
	end,
}
"##;

const GATED_CARRY_GRID: &str = r##"
return mod {
	init = function() return { log = "" } end,
	view = function(state, app)
		local movable = app.modifiers.cmd
		return shell(state, ui.row { grow = true, gap = "small",
			ui.column { grow = true, carry = { pane = "p1" }, carry_on = "cmd", carry_label = "zsh 1", carry_end = { kind = "end" }, accept = { kind = "drop", target = "p1" }, ui.text { if movable then "pane 1 (move)" else "pane 1" } },
			ui.column { grow = true, carry = { pane = "p2" }, carry_on = "cmd", carry_label = "zsh 2", carry_end = { kind = "end" }, accept = { kind = "drop", target = "p2" }, ui.text { if movable then "pane 2 (move)" else "pane 2" } },
			ui.column { grow = true, carry = { pane = "p3" }, carry_on = "cmd", carry_label = "zsh 3", carry_end = { kind = "end" }, accept = { kind = "drop", target = "p3" }, ui.text { if movable then "pane 3 (move)" else "pane 3" } },
			ui.column { grow = true, carry = { pane = "p4" }, carry_on = "cmd", carry_label = "zsh 4", carry_end = { kind = "end" }, accept = { kind = "drop", target = "p4" }, ui.text { if movable then "pane 4 (move)" else "pane 4" } },
		})
	end,
}
"##;

fn time_frames(label: &str, window: &mut Window<'_>, frames: usize, toggle_cmd: bool) {
    use std::time::{Duration, Instant};
    for _ in 0..20 {
        window.cx.update(|w, cx| {
            w.refresh();
            w.simulate_next_frame(cx);
        });
        window.cx.run_until_parked();
    }
    let mut samples: Vec<Duration> = Vec::with_capacity(frames);
    for i in 0..frames {
        let t0 = Instant::now();
        if toggle_cmd {
            let mods = if i % 2 == 0 {
                Modifiers::command()
            } else {
                Modifiers::none()
            };
            window.cx.simulate_event(ModifiersChangedEvent {
                modifiers: mods,
                capslock: Default::default(),
            });
        }
        window.cx.update(|w, cx| {
            w.refresh();
            w.simulate_next_frame(cx);
        });
        window.cx.run_until_parked();
        samples.push(t0.elapsed());
    }
    samples.sort_unstable();
    let pct = |p: f64| {
        let idx = (((samples.len() as f64) * p).ceil() as usize).saturating_sub(1);
        samples[idx.min(samples.len() - 1)].as_secs_f64() * 1_000.0
    };
    println!(
        "{label} (n={frames}): p50={:.3} ms  p95={:.3} ms  p99={:.3} ms  max={:.3} ms",
        pct(0.50),
        pct(0.95),
        pct(0.99),
        samples[samples.len() - 1].as_secs_f64() * 1_000.0,
    );
}

/// Benchmarks GPUI frame rendering for plain `carry`, idle `carry_on`, armed
/// `carry_on` (capture shields mounted), and Cmd modifier toggling:
///
///   cargo test --release --locked -p moonframe --no-default-features --features markdown \
///     e2e::carry_modifiers::bench_carry_render_frames -- --ignored --nocapture
#[gpui_kit::test]
#[ignore]
fn bench_carry_render_frames(cx: &mut TestAppContext) {
    let mut plain = open(cx, PLAIN_CARRY_GRID);
    time_frames("[gpui] 4-pane plain carry", &mut plain, 200, false);
    drop(plain);

    let mut gated = open(cx, GATED_CARRY_GRID);
    time_frames("[gpui] 4-pane carry_on idle", &mut gated, 200, false);
    gated.set_modifiers(Modifiers::command());
    time_frames(
        "[gpui] 4-pane carry_on armed (Cmd held)",
        &mut gated,
        200,
        false,
    );
    gated.set_modifiers(Modifiers::none());
    time_frames(
        "[gpui] 4-pane carry_on + Cmd toggle/frame",
        &mut gated,
        200,
        true,
    );
}
