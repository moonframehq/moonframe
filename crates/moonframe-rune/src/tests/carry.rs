//! A row's `carry` onto one that `accept`s it, and `hover`, as their mods
//! hear them.

use super::*;

const BOARD: &str = r#"
return mod {
	init = function() return { said = "nothing", hovered = "no" } end,
	update = function(state, msg)
		if msg.got then state.said = msg.phase .. " " .. tostring(msg.carry.card) .. " from " .. msg.from end
		if msg.near then state.hovered = msg.phase end
		return state
	end,
	view = function(state)
		return ui.column {
			gap = "large",
			ui.row { height = 40, width = 200, shrink = false, carry = { card = 7 }, ui.text "card" },
			ui.row { height = 80, width = 300, shrink = false, accept = { got = true }, ui.text "column" },
			ui.row { height = 40, width = 200, shrink = false, hover = true, pointer = { near = true }, ui.text "hover me" },
			ui.text { state.said },
			ui.text { "hovered " .. state.hovered },
		}
	end,
}"#;

fn board() -> (TempDir, Runtime<Ui>) {
    let dir = folder(BOARD);
    let mut window = Runtime::new(
        Ui::open(dir.path().to_owned(), None),
        view,
        (600., 400.),
        Env::new(true, 2.),
    );
    settle(&mut window);
    (dir, window)
}

fn centre_of(window: &Runtime<Ui>, said: &str) -> (f32, f32) {
    let [x, y, w, h] = rect_of(window, |element| element.text.as_deref() == Some(said));
    (x + w / 2., y + h / 2.)
}

#[test]
fn a_card_dropped_on_a_column_tells_the_column() {
    let (_dir, mut window) = board();
    let (cx, cy) = centre_of(&window, "card");
    let (tx, ty) = centre_of(&window, "column");
    window.pointer_down(cx, cy);
    settle(&mut window);
    window.pointer_move(tx, ty);
    settle(&mut window);
    assert!(
        shows(&window, "over 7 from shell"),
        "it hears the card over it"
    );
    window.pointer_up(tx, ty);
    settle(&mut window);
    assert!(shows(&window, "drop 7 from shell"), "and the drop");
}

#[test]
fn a_card_dropped_elsewhere_tells_nothing_of_a_drop() {
    let (_dir, mut window) = board();
    let (cx, cy) = centre_of(&window, "card");
    window.pointer_down(cx, cy);
    window.pointer_move(cx + 5., cy + 300.);
    window.pointer_up(cx + 5., cy + 300.);
    settle(&mut window);
    assert!(shows(&window, "nothing"));
}

#[test]
fn hovering_a_row_says_so_and_leaving_it_too() {
    let (_dir, mut window) = board();
    let (hx, hy) = centre_of(&window, "hover me");
    window.pointer_move(hx, hy);
    settle(&mut window);
    assert!(shows(&window, "hovered hover"));
    window.pointer_move(hx, hy + 200.);
    settle(&mut window);
    assert!(shows(&window, "hovered leave"));
}

#[test]
fn a_press_inside_a_button_cancels_on_blur_without_clicking() {
    let dir = folder(
        r#"
return mod {
    init = function() return { log = "" } end,
    update = function(state, msg)
        local event = if type(msg) == "string" then msg elseif msg.cancelled then "cancel" else msg.phase
        state.log ..= "|" .. event
        return state
    end,
    view = function(state)
        return ui.column {
            ui.row { msg = "activate", tooltip = "Speak",
                ui.row { width = 40, height = 40, pointer = { cancel_on_loss = true }, ui.text "Mic" },
            },
            ui.text { "log" .. state.log },
        }
    end,
}"#,
    );
    let mut window = Runtime::new(
        Ui::open(dir.path().to_owned(), None),
        view,
        (600., 400.),
        Env::new(true, 2.),
    );
    window.window_focus(true);
    settle(&mut window);
    let (x, y) = centre_of(&window, "Mic");
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(&mut window);
    assert!(shows(&window, "log|down|up"));
    window.pointer_down(x, y);
    settle(&mut window);
    window.window_focus(false);
    window.pointer_up(x, y);
    settle(&mut window);
    assert!(shows(&window, "log|down|up|down|cancel"));
}

const GATED_BOARD: &str = r#"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if type(msg) ~= "table" then return state end
		if msg.inner and msg.phase == "down" then
			state.log ..= "|inner"
		elseif msg.got and msg.phase == "drop" then
			state.log ..= "|drop:" .. msg.carry.pane .. ":" .. tostring(msg.cmd == true)
		elseif msg.ended then
			state.log ..= "|end:" .. msg.phase .. ":" .. msg.carry.pane
		end
		return state
	end,
	view = function(state, app)
		local mod_tag = if app.modifiers.cmd then "cmd-on" else "cmd-off"
		return ui.column {
			gap = "large",
			ui.text { mod_tag },
			ui.row {
				height = 60,
				width = 200,
				shrink = false,
				carry = { pane = "p1" },
				carry_on = "cmd",
				carry_label = "Pane 1",
				carry_end = { ended = true },
				ui.row { grow = true, pointer = { inner = true }, ui.text "inner" },
			},
			ui.row { height = 60, width = 200, shrink = false, accept = { got = true }, ui.text "target" },
			ui.text { "log:" .. state.log },
		}
	end,
}"#;

#[test]
fn carry_on_gates_drags_until_its_modifier_is_held_and_escape_cancels() {
    let dir = folder(GATED_BOARD);
    let mut window = Runtime::new(
        Ui::open(dir.path().to_owned(), None),
        view,
        (600., 400.),
        Env::new(true, 2.),
    );
    settle(&mut window);
    assert!(shows(&window, "cmd-off"));

    let (ix, iy) = centre_of(&window, "inner");
    let (tx, ty) = centre_of(&window, "target");

    // Without Cmd held, dragging over the pane reaches the inner pointer control
    // and never starts a pane carry.
    window.pointer_down(ix, iy);
    settle(&mut window);
    window.pointer_move(tx, ty);
    settle(&mut window);
    window.pointer_up(tx, ty);
    settle(&mut window);
    assert_eq!(logged(&window), "|inner");

    // Holding Cmd updates `app.modifiers.cmd` and arms the capture shield.
    let cmd_down = KeyEvent {
        key: Key::Modifier {
            modifier: rune::Modifier::SuperLeft,
            pressed: true,
        },
        mods: Mods {
            logo: true,
            ..Mods::default()
        },
    };
    window.update(|ui, tx| {
        assert!(!ui.key(&cmd_down, tx));
    });
    settle(&mut window);
    assert!(shows(&window, "cmd-on"));

    // Cmd-dragging from inside the pane lifts it, skips inner, drops on target,
    // and fires carry_end with phase="drop".
    window.pointer_down(ix, iy);
    settle(&mut window);
    window.pointer_move(tx, ty);
    settle(&mut window);
    assert!(shows(&window, "Pane 1"), "compact carry_label chip shows");
    window.pointer_up(tx, ty);
    settle(&mut window);
    assert_eq!(logged(&window), "|inner|drop:p1:true|end:drop:p1");

    // Pressing Escape mid-drag cancels and fires carry_end with phase="cancel".
    window.pointer_down(ix, iy);
    settle(&mut window);
    window.pointer_move(tx, ty);
    settle(&mut window);
    window.update(|ui, tx| {
        assert!(ui.key(
            &KeyEvent {
                key: Key::Escape,
                mods: Mods {
                    logo: true,
                    ..Mods::default()
                },
            },
            tx,
        ));
    });
    window.pointer_up(tx, ty);
    settle(&mut window);
    assert_eq!(
        logged(&window),
        "|inner|drop:p1:true|end:drop:p1|end:cancel:p1"
    );

    // Releasing Cmd restores `app.modifiers.cmd = false`.
    let cmd_up = KeyEvent {
        key: Key::Modifier {
            modifier: rune::Modifier::SuperLeft,
            pressed: false,
        },
        mods: Mods::default(),
    };
    window.update(|ui, tx| {
        assert!(!ui.key(&cmd_up, tx));
    });
    settle(&mut window);
    assert!(shows(&window, "cmd-off"));
}

const PLAIN_GRID: &str = r#"
return mod {
	view = function()
		return ui.row { grow = true, gap = "small",
			ui.column { grow = true, carry = { pane = "p1" }, accept = { kind = "drop", target = "p1" }, ui.text "pane 1" },
			ui.column { grow = true, carry = { pane = "p2" }, accept = { kind = "drop", target = "p2" }, ui.text "pane 2" },
			ui.column { grow = true, carry = { pane = "p3" }, accept = { kind = "drop", target = "p3" }, ui.text "pane 3" },
			ui.column { grow = true, carry = { pane = "p4" }, accept = { kind = "drop", target = "p4" }, ui.text "pane 4" },
		}
	end,
}"#;

const GATED_GRID: &str = r#"
return mod {
	view = function(_, app)
		local movable = app.modifiers.cmd
		return ui.row { grow = true, gap = "small",
			ui.column { grow = true, carry = { pane = "p1" }, carry_on = "cmd", carry_label = "zsh 1", carry_end = { kind = "end" }, accept = { kind = "drop", target = "p1" }, ui.text { if movable then "pane 1 (move)" else "pane 1" } },
			ui.column { grow = true, carry = { pane = "p2" }, carry_on = "cmd", carry_label = "zsh 2", carry_end = { kind = "end" }, accept = { kind = "drop", target = "p2" }, ui.text { if movable then "pane 2 (move)" else "pane 2" } },
			ui.column { grow = true, carry = { pane = "p3" }, carry_on = "cmd", carry_label = "zsh 3", carry_end = { kind = "end" }, accept = { kind = "drop", target = "p3" }, ui.text { if movable then "pane 3 (move)" else "pane 3" } },
			ui.column { grow = true, carry = { pane = "p4" }, carry_on = "cmd", carry_label = "zsh 4", carry_end = { kind = "end" }, accept = { kind = "drop", target = "p4" }, ui.text { if movable then "pane 4 (move)" else "pane 4" } },
		}
	end,
}"#;

fn time_rune_frames(label: &str, window: &mut Runtime<Ui>, frames: usize, toggle_cmd: bool) {
    use std::time::{Duration, Instant};
    for _ in 0..20 {
        window.frame(FRAME);
    }
    let mut samples: Vec<Duration> = Vec::with_capacity(frames);
    for i in 0..frames {
        let t0 = Instant::now();
        if toggle_cmd {
            let on = i % 2 == 0;
            let event = KeyEvent {
                key: Key::Modifier {
                    modifier: rune::Modifier::SuperLeft,
                    pressed: on,
                },
                mods: Mods {
                    logo: on,
                    ..Mods::default()
                },
            };
            window.update(|ui, tx| {
                ui.key(&event, tx);
            });
        }
        window.frame(FRAME);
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

/// Benchmarks Rune frame rendering for plain `carry`, idle `carry_on`, armed
/// `carry_on`, and Cmd modifier toggling:
///
///   cargo test --release --locked -p moonframe-rune --lib \
///     tests::carry::bench_rune_carry_frames -- --ignored --nocapture
#[test]
#[ignore]
fn bench_rune_carry_frames() {
    let dir = folder(PLAIN_GRID);
    let mut plain = Runtime::new(
        Ui::open(dir.path().to_owned(), None),
        view,
        (900., 500.),
        Env::new(true, 2.),
    );
    settle(&mut plain);
    time_rune_frames("[rune] 4-pane plain carry", &mut plain, 200, false);

    let dir = folder(GATED_GRID);
    let mut gated = Runtime::new(
        Ui::open(dir.path().to_owned(), None),
        view,
        (900., 500.),
        Env::new(true, 2.),
    );
    settle(&mut gated);
    time_rune_frames("[rune] 4-pane carry_on idle", &mut gated, 200, false);
    gated.update(|ui, tx| {
        ui.key(
            &KeyEvent {
                key: Key::Modifier {
                    modifier: rune::Modifier::SuperLeft,
                    pressed: true,
                },
                mods: Mods {
                    logo: true,
                    ..Mods::default()
                },
            },
            tx,
        );
    });
    settle(&mut gated);
    time_rune_frames(
        "[rune] 4-pane carry_on armed (Cmd held)",
        &mut gated,
        200,
        false,
    );
    time_rune_frames(
        "[rune] 4-pane carry_on + Cmd toggle/frame",
        &mut gated,
        200,
        true,
    );
}
