//! `ui.list` with `row_height = { estimate = n }`: rows as tall as what they
//! hold, of which only those near the screen are drawn. What shows stays
//! where it is as others turn out taller or shorter than the estimate.

use {super::*, gpui_kit::MouseButton};

/// 100 rows of different heights in a list 200 high, one of which (`mark`)
/// is found by its class.
const ROWS: &str = r##"
return mod {
	init = function() return { log = "", mark = 60, count = 100, tall = false, wide = false } end,
	update = function(state, msg)
		if msg == "tall" then state.tall = not state.tall end
		if msg == "wide" then state.wide = not state.wide end
		if msg == "end" then state.target = { row = 90, seq = (state.target and state.target.seq or 0) + 1 } end
		if msg == "above" then state.above = 40 end
		if type(msg) == "table" then state.log = `hit {msg.hit}` end
	end,
	view = function(state)
		local rows = {}
		for i = 1 - (state.above or 0), state.count do
			local mark = i == state.mark
			table.insert(rows, ui.column { key = `row-{i}`, class = if mark then "mark" elseif i == 90 then "late" else nil,
				msg = { hit = i }, height = if mark and state.tall then 90 else 20 + i % 3 * 10, ui.text { `row {i}` } })
		end
		return shell(state, ui.column {
			ui.row { ui.row { class = "tall", msg = "tall", ui.text "Tall" }, ui.row { class = "wide", msg = "wide", ui.text "Wide" },
				ui.row { class = "end", msg = "end", ui.text "End" }, ui.row { class = "above", msg = "above", ui.text "Above" } },
			ui.column { class = "feed", height = 200, width = if state.wide then 500 else 300, gap = "none", ui.list { grow = true, count = #rows, row_height = { estimate = 45 }, SCROLL
				row = function(i) return rows[i] end } },
		})
	end,
}
"##;

fn rows(props: &str) -> String {
    ROWS.replace("SCROLL", props)
}

/// The first `count` rows' heights added up.
fn heights(count: usize) -> f32 {
    (1..=count).map(|i| 20. + (i % 3 * 10) as f32).sum()
}

fn near(a: Pixels, b: f32) -> bool {
    (f32::from(a) - b).abs() < 1.
}

#[gpui_kit::test]
fn rows_are_drawn_only_near_the_screen(cx: &mut TestAppContext) {
    let mut window = open(cx, &rows(""));
    let feed = window.bounds("feed");
    assert!(!window.shows("mark"), "row 60 is far");
    window.wheel("feed", heights(59));
    let mark = window.bounds("mark");
    // The rows above hold their height, so it is at the very top.
    assert!(near(mark.top(), f32::from(feed.top())), "{mark:?} {feed:?}");
    window.click("mark");
    assert_eq!(window.log(), "hit 60");
    window.wheel("feed", -heights(59));
    assert!(!window.shows("mark"), "far again");
}

#[gpui_kit::test]
fn a_row_shows_in_the_very_frame_a_jump_reaches_it(cx: &mut TestAppContext) {
    let mut window = open(cx, &rows(""));
    let feed = window.bounds("feed");
    window.cx.simulate_event(ScrollEvent {
        position: feed.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-heights(59)))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    window.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert!(window.shows("mark"));
}

#[gpui_kit::test]
fn a_row_off_screen_that_changes_takes_its_new_height(cx: &mut TestAppContext) {
    let mut window = open(cx, &rows(""));
    window.click("tall");
    window.wheel("feed", heights(59));
    let feed = window.bounds("feed");
    let mark = window.bounds("mark");
    assert!(near(mark.top(), f32::from(feed.top())), "{mark:?} {feed:?}");
    assert!(near(mark.size.height, 90.), "{mark:?}");
}

#[gpui_kit::test]
fn a_row_asked_for_comes_into_view(cx: &mut TestAppContext) {
    let mut window = open(cx, &rows("scroll_to = state.target,"));
    assert!(!window.shows("late"));
    window.click("end");
    let (feed, late) = (window.bounds("feed"), window.bounds("late"));
    assert!(
        near(late.bottom(), f32::from(feed.bottom())),
        "{late:?} {feed:?}"
    );
}

#[gpui_kit::test]
fn a_list_that_follows_stays_at_its_end(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        &rows("follow = true,").replace("mark = 60", "mark = 100"),
    );
    let (feed, mark) = (window.bounds("feed"), window.bounds("mark"));
    assert!(
        near(mark.bottom(), f32::from(feed.bottom())),
        "{mark:?} {feed:?}"
    );
    window.click("tall");
    let mark = window.bounds("mark");
    assert!(
        near(mark.bottom(), f32::from(feed.bottom())),
        "{mark:?} {feed:?}"
    );
}

#[gpui_kit::test]
fn rows_arriving_above_leave_the_one_being_read_in_place(cx: &mut TestAppContext) {
    let mut window = open(cx, &rows(""));
    window.wheel("feed", heights(59) - 50.);
    let before = window.bounds("mark");
    window.click("above");
    window.settle();
    let after = window.bounds("mark");
    assert!(
        near(after.top(), f32::from(before.top())),
        "{before:?} {after:?}"
    );
}

/// Older rows read at the very top, by a button there: the first row under it
/// stays where it is.
#[gpui_kit::test]
fn older_rows_arriving_at_the_top_of_a_list_that_follows_go_above(cx: &mut TestAppContext) {
    let source = rows("follow = true,").replace("mark = 60", "mark = 1").replace(
        "return shell(state, ui.column {",
        "table.insert(rows, 1, ui.row { height = 28, ui.text \"Show earlier\" })\n\t\treturn shell(state, ui.column {",
    );
    let mut window = open(cx, &source);
    window.wheel("feed", -100_000.);
    let (feed, before) = (window.bounds("feed"), window.bounds("mark"));
    assert!(near(before.top() - feed.top(), 28.), "{before:?} {feed:?}");
    window.click("above");
    window.settle();
    let after = window.bounds("mark");
    assert!(
        near(after.top(), f32::from(before.top())),
        "{before:?} {after:?}"
    );
}

/// Text that wraps: its rows are as high as the column is narrow.
#[gpui_kit::test]
fn rows_wrap_again_when_the_list_changes_width(cx: &mut TestAppContext) {
    let text = "ui.text { `row {i} says a good deal more than fits on one line of a column this narrow, whatever the font`, wrap = true }";
    let source = rows("").replace("ui.text { `row {i}` }", text).replace(
        "height = if mark and state.tall then 90 else 20 + i % 3 * 10,",
        "",
    );
    let mut window = open(cx, &source);
    let place = |window: &mut Window<'_>| {
        window.wheel("feed", 100_000.);
        window.wheel("feed", -100.);
        let app = window.app.clone();
        window.cx.update(|window, cx| {
            app.update(cx, |_, cx| cx.notify());
            window.refresh();
        });
        window.settle();
        window.bounds("last")
    };
    let source_last = |s: &str| {
        s.replace(
            "elseif i == 90 then \"late\"",
            "elseif i == 100 then \"last\"",
        )
    };
    drop(window);
    window = open(cx, &source_last(&source));
    let narrow = place(&mut window);
    window.wheel("feed", -100_000.);
    window.click("wide");
    let wide = place(&mut window);
    assert!(wide.size.height < narrow.size.height, "{wide:?} {narrow:?}");
    // The end is where the rows' new heights put it.
    assert!(
        near(wide.top() - narrow.bottom(), -f32::from(wide.size.height)),
        "{wide:?} {narrow:?}"
    );
}

/// What is copied is what is drawn: the rows a selection runs over stay.
#[gpui_kit::test]
fn rows_selected_stay_drawn_as_the_list_scrolls(cx: &mut TestAppContext) {
    let source = rows("")
        .replace("ui.text { `row {i}` }", "ui.markdown { text = `row {i}` }")
        .replace("msg = { hit = i },", "")
        .replace("mark = 60", "mark = 2");
    let mut window = open(cx, &source);
    let feed = window.bounds("feed");
    let from = feed.origin + point(px(2.), px(12.));
    let to = from + point(px(60.), px(60.));
    let left = MouseButton::Left;
    window.cx.simulate_mouse_down(from, left, Modifiers::none());
    window.cx.simulate_mouse_move(to, left, Modifiers::none());
    window.cx.simulate_mouse_up(to, left, Modifiers::none());
    window.settle();
    window.wheel("feed", 1500.);
    assert!(window.shows("mark"), "selected");
    window.click_at(feed.center());
    window.wheel("feed", 600.);
    assert!(!window.shows("mark"), "nothing is");
}

/// A document comes back with its text parsed, in the frame it is reached.
#[gpui_kit::test]
fn a_document_scrolled_back_to_is_as_it_was(cx: &mut TestAppContext) {
    let source = rows("")
        .replace(
            "ui.text { `row {i}` }",
            "ui.markdown { text = `# Row {i}\\n\\nSome **text** of it.\\n\\n- one\\n- two` }",
        )
        .replace(
            "height = if mark and state.tall then 90 else 20 + i % 3 * 10,",
            "",
        )
        .replace("mark = 60", "mark = 2");
    let mut window = open(cx, &source);
    let before = window.bounds("mark");
    assert!(before.size.height > px(60.), "{before:?}");
    window.wheel("feed", 4000.);
    assert!(!window.shows("mark"));
    window.wheel("feed", -4000.);
    let after = window.bounds("mark");
    assert_eq!(before, after);
}

/// Whether `source`, scrolled down, comes to rest: its scrollbar fades, and
/// from then on nothing asks for a frame.
fn rests(cx: &mut TestAppContext, source: &str) -> bool {
    let mut window = open(cx, source);
    window.wheel("feed", heights(59));
    let app = window.app.clone();
    let told = std::rc::Rc::new(std::cell::Cell::new(0));
    let _watch = window.cx.update(|_, cx| {
        let told = told.clone();
        cx.observe(&app, move |_, _| told.set(told.get() + 1))
    });
    (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        told.set(0);
        window.settle();
        told.get() == 0
    })
}

#[gpui_kit::test]
fn a_window_with_measured_rows_is_idle(cx: &mut TestAppContext) {
    assert!(rests(cx, &rows("")));
}

/// Rows so short that a list cannot build all it would like to around the
/// screen: those showing are there, and it does not keep asking for more.
#[gpui_kit::test]
fn very_short_rows_fill_the_list_and_leave_it_idle(cx: &mut TestAppContext) {
    let measured = r#"return mod { init = function() return { log = "" } end, view = function(state)
	return shell(state, ui.column { class = "feed", height = 700, gap = "none", ui.list { grow = true, count = 20000, row_height = { estimate = 1 },
		row = function(i) return ui.row { key = `r{i}`, class = if i == 5600 then "mark" else nil, height = 1 } end } })
end }"#;
    let mut window = open(cx, measured);
    window.wheel("feed", 5000.);
    let (feed, mark) = (window.bounds("feed"), window.bounds("mark"));
    assert!(near(mark.top() - feed.top(), 599.), "{mark:?} {feed:?}");
    drop(window);
    assert!(rests(cx, measured));
}
