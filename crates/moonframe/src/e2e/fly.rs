//! A row with `fly` travels to its new place when its mod draws it in
//! another container, its siblings slide along, and `landed` follows.

use {super::*, gpui_kit::MouseButton};

fn board(transition: &str) -> String {
    format!(
        r##"
return mod {{
	init = function() return {{ log = "", at = "left", wide = false }} end,
	update = function(state, msg)
		if msg == "move" then state.at = if state.at == "left" then "right" else "left" end
		if msg == "move" then state.moved = true end
		if msg == "show" then state.shown = true end
		if msg == "widen" then state.wide = true end
		if msg == "landed" then logged(state, "landed") end
	end,
	styles = {{ [".card"] = {{ transition = "{transition}" }} }},
	view = function(state)
		local card = ui.row {{ class = "moves card", fly = "a", landed = if state.moved then "landed" else nil, width = 80, height = 40 }}
		local stays = ui.row {{ class = "stays card", fly = "b", width = 80, height = 40 }}
		return shell(state, ui.column {{
			ui.row {{ class = "move", msg = "move", ui.text {{ "Move" }} }},
			ui.row {{ class = "widen", msg = "widen", ui.text {{ "Widen" }} }},
			ui.row {{ class = "show", msg = "show", ui.text {{ "Show" }} }},
			ui.row {{ gap = "none", align = "start",
				ui.column {{ gap = "none", width = if state.wide then 300 else 200, state.at == "left" and card, stays }},
				ui.column {{ gap = "none", width = 200, state.at == "right" and card,
					state.shown and ui.row {{ fly = "c", landed = "landed", width = 80, height = 40 }} }},
			}},
		}})
	end,
}}
"##
    )
}

#[gpui_kit::test]
fn a_card_sets_out_from_where_it_was(cx: &mut TestAppContext) {
    let mut window = open(cx, &board("10s linear"));
    window.settle();
    let (moves, stays) = (window.bounds("moves"), window.bounds("stays"));
    window.click("move");
    window.settle();
    // Barely under way, both are about where they were, at their own size.
    let (card, sibling) = (window.bounds("moves"), window.bounds("stays"));
    assert_eq!(card.size, moves.size);
    assert!(
        (card.left() - moves.left()).abs() < px(20.),
        "{card:?} {moves:?}"
    );
    assert!(
        (sibling.top() - stays.top()).abs() < px(5.),
        "{sibling:?} {stays:?}"
    );
    std::thread::sleep(std::time::Duration::from_millis(500));
    window.settle();
    let later = window.bounds("moves").left();
    assert!(later > card.left(), "{later} {card:?}");
}

#[gpui_kit::test]
fn it_arrives_and_says_so(cx: &mut TestAppContext) {
    let mut window = open(cx, &board("80ms ease-out"));
    window.settle();
    let (moves, stays) = (window.bounds("moves"), window.bounds("stays"));
    window.click("move");
    std::thread::sleep(std::time::Duration::from_millis(120));
    window.settle();
    assert_eq!(window.bounds("moves").left(), moves.left() + px(200.));
    assert_eq!(window.bounds("stays").top(), stays.top() - px(40.));
    window
        .cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(100));
    window.settle();
    assert_eq!(window.log(), "|landed");
}

/// Its place moved, it did not: a wider column takes it along at once.
#[gpui_kit::test]
fn a_change_of_size_around_it_is_no_flight(cx: &mut TestAppContext) {
    let mut window = open(cx, &board("10s linear"));
    window.settle();
    let stays = window.bounds("stays");
    window.click("widen");
    window.settle();
    assert_eq!(window.bounds("stays"), stays);
    assert_eq!(window.log(), "");
}

#[gpui_kit::test]
fn without_a_transition_it_jumps(cx: &mut TestAppContext) {
    let mut window = open(cx, &board("none"));
    window.settle();
    let moves = window.bounds("moves");
    window.click("move");
    window.settle();
    assert_eq!(window.bounds("moves").left(), moves.left() + px(200.));
    assert_eq!(window.log(), "|landed");
}

/// One that was not there before is there at once, and says so, so a view
/// that waits for it goes on.
#[gpui_kit::test]
fn a_first_place_is_one_to_land_in(cx: &mut TestAppContext) {
    let mut window = open(cx, &board("80ms linear"));
    window.click("show");
    window.settle();
    window
        .cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(100));
    window.settle();
    assert_eq!(window.log(), "|landed");
}

const COLUMNS: &str = r#"
local kanban_column = use "kanban-column"
return mod {
	init = function() return { log = "", at = "left" } end,
	update = function(state, msg)
		if msg.into and msg.phase == "drop" then state.at = msg.into end
	end,
	view = function(state)
		local function column(id)
			local here = state.at == id
			return kanban_column { title = id, width = 200, accept = { into = id }, fly = { here and "a" or "z" },
				if here then ui.row { class = "card", carry = "a", width = 80, height = 40 }
					else ui.row { class = `spot-{id}`, width = 40, height = 40 },
			}
		end
		return shell(state, ui.row { gap = "none", align = "start", column "left", column "right" })
	end,
	styles = { [".kanban-column-card"] = { transition = "10s linear" } },
}
"#;

/// The card itself is under the pointer, by where it was taken, and what it
/// is over hears it; let go, it goes from there to its place.
#[gpui_kit::test]
fn a_carried_card_follows_the_pointer_and_sets_out_from_it(cx: &mut TestAppContext) {
    let mut window = simple_drag::open_simple_with(cx, COLUMNS);
    window.settle();
    let (card, spot) = (window.bounds("card"), window.bounds("spot-right"));
    assert!(card.left() + px(150.) < spot.left());
    let (from, to) = (card.center(), spot.center());
    let lifted = lift(&mut window, from, to);
    let shift = to - lifted;
    let held = window.bounds("card");
    assert_eq!(held.size, card.size);
    assert_eq!(held.origin, card.origin + shift, "{held:?} {card:?}");
    window
        .cx
        .simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    window.settle();
    let dropped = window.bounds("card");
    assert!(near(dropped, held), "{dropped:?} {held:?}");
    // It is the right column's now, on its way there.
    window.bounds("spot-left");
}

/// Let go over nothing that takes it, it goes back rather than jumping, and
/// a click finds it as before.
#[gpui_kit::test]
fn a_card_let_go_over_nothing_goes_back(cx: &mut TestAppContext) {
    let quick = COLUMNS.replace("10s linear", "80ms linear");
    for (source, back) in [(COLUMNS, false), (quick.as_str(), true)] {
        let mut window = simple_drag::open_simple_with(cx, source);
        window.settle();
        let card = window.bounds("card");
        let below = card.center() + point(px(30.), px(300.));
        lift(&mut window, card.center(), below);
        let held = window.bounds("card");
        assert!(held.top() > card.top() + px(200.), "{held:?} {card:?}");
        window
            .cx
            .simulate_mouse_up(below, MouseButton::Left, Modifiers::none());
        if !back {
            window.settle();
            let dropped = window.bounds("card");
            assert!(near(dropped, held), "{dropped:?} {held:?}");
            continue;
        }
        window.settle();
        std::thread::sleep(std::time::Duration::from_millis(120));
        window.settle();
        assert_eq!(window.bounds("card"), card);
        lift(&mut window, card.center(), below);
        assert!(window.bounds("card").top() > card.top() + px(200.));
    }
}

/// Taken along before it was down, it has not landed: it says so once let go
/// and in its place.
#[gpui_kit::test]
fn a_card_under_the_pointer_has_not_landed(cx: &mut TestAppContext) {
    const CARD: &str = r#"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "landed" then logged(state, "landed") end
	end,
	styles = { [".card"] = { transition = "1s linear" } },
	view = function(state)
		return shell(state, ui.row { class = "card", fly = "a", landed = "landed", carry = "a", width = 80, height = 40 })
	end,
}
"#;
    let mut window = open(cx, CARD);
    window.settle();
    let from = window.bounds("card").center();
    let below = from + point(px(30.), px(300.));
    let wait = std::time::Duration::from_millis(1100);
    lift(&mut window, from, below);
    window.cx.executor().advance_clock(wait);
    window.settle();
    assert_eq!(window.log(), "");
    window
        .cx
        .simulate_mouse_up(below, MouseButton::Left, Modifiers::none());
    window.settle();
    assert_eq!(window.log(), "");
    window.cx.executor().advance_clock(wait);
    window.settle();
    assert_eq!(window.log(), "|landed");
    // Said once: a later drag that ends where it began is no landing.
    std::thread::sleep(wait);
    window.settle();
    lift(&mut window, from, below);
    window
        .cx
        .simulate_mouse_up(below, MouseButton::Left, Modifiers::none());
    window.settle();
    window.cx.executor().advance_clock(wait);
    window.settle();
    assert_eq!(window.log(), "|landed");
}

fn near(one: Bounds<Pixels>, other: Bounds<Pixels>) -> bool {
    let apart = one.origin - other.origin;
    apart.x.abs() < px(8.) && apart.y.abs() < px(8.)
}

/// Presses at `from` and drags to `to`. Where the drag began: the first of
/// its steps lifts what is there, the others take it along.
fn lift(window: &mut Window<'_>, from: Point<Pixels>, to: Point<Pixels>) -> Point<Pixels> {
    const STEPS: u8 = 8;
    let none = Modifiers::none();
    let at = |step: u8| from + (to - from) * (f32::from(step) / f32::from(STEPS));
    window.cx.simulate_mouse_down(from, MouseButton::Left, none);
    for step in 1..=STEPS {
        window
            .cx
            .simulate_mouse_move(at(step), Some(MouseButton::Left), none);
        window.settle();
    }
    at(1)
}
