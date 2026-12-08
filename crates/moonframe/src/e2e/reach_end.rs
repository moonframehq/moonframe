//! A notes page that loads older notes as the reader nears its end: the
//! scrolling column, list or pane asks once as its end comes within reach,
//! again once the page arrived or the reader came back, and never on every
//! frame.

use super::*;

/// The shell's update and init for a page of notes three at a time, up to
/// `pages` pages: `more` logs and adds a page while there is one.
fn notes(pages: usize, view: &str) -> String {
    format!(
        r##"
return mod {{
	init = function()
		return {{ log = "", count = 3 }}
	end,
	update = function(state, msg)
		if msg == "more" then
			logged(state, `more {{state.count}}`)
			if state.count < {pages} * 3 then
				state.count += 3
			end
		end
	end,
	view = function(state)
		local function note(i)
			return ui.row {{ class = `note-{{i}}`, height = 40, shrink = false, ui.text {{ `note {{i}}` }} }}
		end
		local notes = {{}}
		for i = 1, state.count do
			table.insert(notes, note(i))
		end
		return shell(state, {view})
	end,
}}
"##
    )
}

impl Window<'_> {
    /// Settles until the log stops changing: each page that arrives may
    /// ask for the next, one frame later.
    fn settled_log(&mut self) -> String {
        let mut log = self.log();
        for _ in 0..8 {
            self.settle();
            let now = self.log();
            if now == log {
                return now;
            }
            log = now;
        }
        panic!("still asking: {log}");
    }
}

const COLUMN: &str = r#"ui.column { class = "notes", height = 200, gap = "none", scroll = true,
	reach_end = "more", reach_end_within = 40, table.unpack(notes) }"#;

#[gpui_kit::test]
fn a_column_asks_until_it_fills_then_as_the_reader_reaches_its_end(cx: &mut TestAppContext) {
    let mut window = open(cx, &notes(10, COLUMN));
    // Three notes (120 px) do not fill the 200 px column: its end shows, so
    // it asks. Six (240 px) leave the end 40 px off, within reach: again.
    // Nine (360 px) put it 160 px off: it waits.
    assert_eq!(window.settled_log(), "|more 3|more 6");
    // Drawing again asks nothing.
    window.settle();
    assert_eq!(window.log(), "|more 3|more 6");
    // Scrolled to the end, it asks once for the next page.
    window.wheel("notes", 2000.0);
    assert_eq!(window.settled_log(), "|more 3|more 6|more 9");
    // The page arrived below without moving what the reader sees: the
    // ninth note still ends where the column does.
    let (notes, ninth) = (window.bounds("notes"), window.bounds("note-9"));
    assert!(
        (ninth.bottom() - notes.bottom()).abs() < px(1.),
        "{ninth:?} at the end of {notes:?}"
    );
    // Down again: once more.
    window.wheel("notes", 2000.0);
    assert_eq!(window.settled_log(), "|more 3|more 6|more 9|more 12");
}

#[gpui_kit::test]
fn with_nothing_more_it_asks_again_only_after_the_reader_came_back(cx: &mut TestAppContext) {
    // Three pages, then nothing more.
    let mut window = open(cx, &notes(3, COLUMN));
    assert_eq!(window.settled_log(), "|more 3|more 6");
    window.wheel("notes", 2000.0);
    assert_eq!(window.settled_log(), "|more 3|more 6|more 9");
    window.settle();
    let asked = "|more 3|more 6|more 9";
    // Nothing arrived: resting at the end, or nudging within reach, asks
    // nothing more.
    window.wheel("notes", 2000.0);
    window.wheel("notes", -20.0);
    assert_eq!(window.settled_log(), asked);
    // Away and back: once more.
    window.wheel("notes", -200.0);
    window.wheel("notes", 2000.0);
    assert_eq!(window.settled_log(), format!("{asked}|more 9"));
}

#[gpui_kit::test]
fn a_following_column_stays_at_its_end_as_pages_arrive(cx: &mut TestAppContext) {
    let view = r#"ui.column { class = "notes", height = 200, gap = "none", scroll = true,
		follow = true, reach_end = "more", reach_end_within = 40, table.unpack(notes) }"#;
    let mut window = open(cx, &notes(4, view));
    // `follow` keeps the reader at the end as each page arrives, so each
    // one asks for the next until there is no more.
    assert_eq!(window.settled_log(), "|more 3|more 6|more 9|more 12");
    let notes = window.bounds("notes");
    let last = window.bounds("note-12");
    assert!(
        (last.bottom() - notes.bottom()).abs() < px(1.),
        "{last:?} at the end of {notes:?}"
    );
}

#[gpui_kit::test]
fn a_list_asks_as_its_last_rows_come_within_reach(cx: &mut TestAppContext) {
    let view = r#"ui.column { class = "notes", height = 200, ui.list {
		count = state.count, row_height = 40, reach_end = "more", reach_end_within = 40,
		row = function(i) return note(i) end } }"#;
    let mut window = open(cx, &notes(10, view));
    assert_eq!(window.settled_log(), "|more 3|more 6");
    window.wheel("notes", 2000.0);
    assert_eq!(window.settled_log(), "|more 3|more 6|more 9");
}

#[gpui_kit::test]
fn a_pane_asks_while_its_column_still_fits(cx: &mut TestAppContext) {
    // The column fills the pane whatever it holds, so only its notes say
    // that a page arrived.
    let view = r#"ui.column { grow = true, ui.hsplit { ui.pane { scroll = true,
		reach_end = "more", ui.column { grow = true, table.unpack(notes) } } } }"#;
    let mut window = open(cx, &notes(3, view));
    assert_eq!(window.settled_log(), "|more 3|more 6|more 9");
}
