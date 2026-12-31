//! Exercise the native ruler through GPUI events and the real Luau message path.
use super::*;

const TIMELINE: &str = r#"
local entries = {}
for i = 1, 80 do
    table.insert(entries, { id = `r{i}`, day = `Day {math.ceil(i / 4)}`, label = `Revision {i}` })
end
return mod {
    init = function() return { log = "", selected = "r1", disabled = false } end,
    update = function(state, msg)
        if msg == "disable" then state.disabled = true
        elseif type(msg) == "table" and msg.msg == "pick" then
            state.selected = msg.revision
            logged(state, `{msg.revision}:{msg.day}`)
        end
    end,
    view = function(state)
        return shell(state, ui.column {
            ui.row { class = "disable", msg = "disable", ui.text "Disable" },
            ui.revision_timeline { entries = entries, selected = state.selected,
                select = "pick", width = 260, height = 400, disabled = state.disabled },
        })
    end,
}
"#;

#[gpui_kit::test]
fn revision_timeline_click_keys_days_and_scrolling(cx: &mut TestAppContext) {
    let mut window = open(cx, TIMELINE);
    let bounds = window.bounds("revision-timeline");
    // Hover is visual only; it must not commit a selection.
    window
        .cx
        .simulate_mouse_move(bounds.center(), None, Modifiers::none());
    window.settle();
    assert_eq!(window.log(), "");
    window.click_at(point(bounds.right() - px(5.0), bounds.top() + px(22.0)));
    window.keys("down");
    assert!(window.log().ends_with("r2:Day 1"), "{}", window.log());
    window.keys("shift-down");
    assert!(window.log().ends_with("r5:Day 2"), "{}", window.log());
    window.keys("shift-up");
    assert!(window.log().ends_with("r4:Day 1"), "{}", window.log());
    window.keys("end");
    assert!(window.log().ends_with("r80:Day 20"), "{}", window.log());
    window.keys("home");
    assert!(window.log().ends_with("r1:Day 1"), "{}", window.log());
    // Scroll to the end, then click the painted bottom tick.
    window.wheel("revision-timeline", 5000.0);
    window.click_at(point(bounds.right() - px(5.0), bounds.bottom() - px(22.0)));
    assert!(window.log().ends_with("r80:Day 20"), "{}", window.log());
    let log = window.log();
    window.click("disable");
    window.click_at(bounds.center());
    window.keys("home");
    assert_eq!(window.log(), log, "disabled rulers do not select");
}

#[gpui_kit::test]
fn revision_timeline_left_chat_rail_previews_without_selecting(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = '', selected = 'a' } end,
    update = function(state, msg)
        state.selected = msg.revision
        logged(state, msg.revision)
    end,
    view = function(state)
        return shell(state, ui.revision_timeline {
            entries = {
                { id = 'a', label = 'First turn' },
                { id = 'b', label = 'Second turn', summary = 'A longer message wrapping into a small preview card.' },
                { id = 'c', label = 'Third turn' },
            }, selected = state.selected, select = 'pick', side = 'left', labels = 'hover',
            dates = false, preview = true, magnification = 3, spread = 0, tick_width = 6,
            width = 300, height = 220,
        })
    end,
}
"#,
    );
    let bounds = window.bounds("revision-timeline");
    window.cx.simulate_mouse_move(
        point(bounds.left() + px(10.0), bounds.center().y),
        None,
        Modifiers::none(),
    );
    window.settle();
    assert_eq!(window.log(), "", "hover only previews");
    window.click_at(point(bounds.left() + px(10.0), bounds.center().y));
    assert_eq!(window.log(), "|b");
    window.keys("shift-down");
    assert_eq!(
        window.log(),
        "|b|c",
        "undated entries navigate as individual turns"
    );
    window.click_at(point(bounds.right() - px(5.0), bounds.top() + px(25.0)));
    assert_eq!(window.log(), "|b|c", "the preview area is not a hit target");
}

#[gpui_kit::test]
fn revision_timeline_reveals_unchanged_endpoints(cx: &mut TestAppContext) {
    let mut window = open(cx, TIMELINE);
    let bounds = window.bounds("revision-timeline");
    let top = point(bounds.right() - px(5.0), bounds.top() + px(22.0));
    let bottom = point(bounds.right() - px(5.0), bounds.bottom() - px(22.0));
    window.click_at(top);
    for (key, scroll, endpoint) in [("home", 5000.0, top), ("end", -5000.0, bottom)] {
        window.keys(key);
        let log = window.log();
        window.wheel("revision-timeline", scroll);
        window.keys(key);
        assert_eq!(
            window.log(),
            log,
            "revealing must not repeat the selection message"
        );
        window.click_at(endpoint);
        assert_eq!(window.log(), log, "{key} must reveal the selected endpoint");
    }
}

#[gpui_kit::test]
fn revision_timeline_multiline_labels_render_plain_and_in_cards(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = '', preview = false } end,
    update = function(state) state.preview = not state.preview end,
    view = function(state)
        return shell(state, ui.column {
            ui.row { class = 'toggle-preview', msg = 'toggle', ui.text 'Preview' },
            ui.revision_timeline {
                entries = { { id = 'a', day = 'Today\nSunday', label = 'First line\r\nSecond line',
                    summary = 'A multiline\npreview body' } },
                selected = 'a', width = 300, height = 220, preview = state.preview,
            },
        })
    end,
}
"#,
    );
    assert!(window.shows("revision-timeline"));
    window.click("toggle-preview");
    assert!(window.shows("revision-timeline"));
}

fn preview_card_clicks(side: &str, cx: &mut TestAppContext) {
    let main = r#"
return mod {
    init = function() return { log = '', selected = 'a' } end,
    update = function(state, msg)
        state.selected = msg.revision
        logged(state, msg.revision)
    end,
    view = function(state)
        return shell(state, ui.revision_timeline {
            entries = {
                { id = 'a', label = 'First turn' },
                { id = 'b', label = 'Second turn', summary = 'Preview body' },
                { id = 'c', label = 'Third turn' },
            }, selected = state.selected, select = 'pick', side = 'SIDE', labels = 'hover',
            dates = false, preview = true, magnification = 4, radius = 1, spread = 0,
            tick_width = 6, width = 300, height = 220,
        })
    end,
}
"#
    .replace("SIDE", side);
    let dir = folder(&main);
    // Settle the lens deterministically, without relying on wall-clock animation time.
    std::fs::write(
        dir.path().join("style.luau"),
        "return style { animation_speed = 0 }",
    )
    .unwrap();
    let mut window = open_in(cx, dir);
    let bounds = window.bounds("revision-timeline");
    let at = |distance| {
        point(
            if side == "left" {
                bounds.left() + px(distance)
            } else {
                bounds.right() - px(distance)
            },
            bounds.center().y,
        )
    };
    window
        .cx
        .simulate_mouse_move(at(10.0), None, Modifiers::none());
    window.settle();
    // The magnified tick is 24px wide, so its card starts 8 + 24 + 12 = 44px in.
    window.click_at(at(50.0));
    assert_eq!(window.log(), "", "the card's inner edge must not select");
    window.click_at(at(10.0));
    assert_eq!(window.log(), "|b", "the rail must remain selectable");
}

#[gpui_kit::test]
fn revision_timeline_left_preview_card_excludes_selection(cx: &mut TestAppContext) {
    preview_card_clicks("left", cx);
}

#[gpui_kit::test]
fn revision_timeline_right_preview_card_excludes_selection(cx: &mut TestAppContext) {
    preview_card_clicks("right", cx);
}

#[gpui_kit::test]
fn revision_timeline_inset_leaves_room_without_extending_the_rail(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = '', selected = 'a' } end,
    update = function(state, msg)
        state.selected = msg.revision
        logged(state, msg.revision)
    end,
    view = function(state)
        return shell(state, ui.revision_timeline {
            entries = {
                { id = 'a', label = '1/2', summary = string.rep('A long prompt. ', 20) },
                { id = 'b', label = '2/2', summary = 'Short.' },
            }, selected = state.selected, select = 'pick', side = 'left', labels = 'hover',
            dates = false, preview = true, spread = 0, tick_width = 6, width = 300,
            height = 228, inset = 100, summary_lines = 8, emphasis = 'summary',
        })
    end,
}
"#,
    );
    let bounds = window.bounds("revision-timeline");
    let at = |y| point(bounds.left() + px(10.0), bounds.top() + px(y));
    // Two 14px slots in the middle: 100 to 114, and 114 to 128.
    window.click_at(at(40.0));
    window.click_at(at(190.0));
    assert_eq!(window.log(), "", "the room for the card is not the rail");
    window.click_at(at(121.0));
    assert_eq!(window.log(), "|b");
    window.click_at(at(107.0));
    assert_eq!(window.log(), "|b|a");
}

#[gpui_kit::test]
fn revision_timeline_inset_taller_than_the_box_still_selects(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = '' } end,
    update = function(state, msg) logged(state, msg.revision) end,
    view = function(state)
        return shell(state, ui.revision_timeline {
            entries = { { id = 'a', label = 'Only', summary = string.rep('line\n', 12) } },
            select = 'pick', side = 'left', labels = 'hover', dates = false, preview = true,
            width = 300, height = 220, inset = 150, summary_lines = 12,
        })
    end,
}
"#,
    );
    let bounds = window.bounds("revision-timeline");
    window.click_at(point(bounds.left() + px(10.0), bounds.center().y));
    assert_eq!(window.log(), "|a");
}

#[gpui_kit::test]
fn revision_timeline_lets_what_surrounds_it_scroll_and_click(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = '' } end,
    update = function(state, msg)
        logged(state, if type(msg) == 'table' then msg.revision else msg)
    end,
    view = function(state)
        return shell(state, ui.column { height = 260, scroll = 'y', gap = 'none',
            ui.row { height = 228, shrink = false, gap = 'none',
                ui.revision_timeline {
                    entries = {
                        { id = 'a', label = '1/2', summary = string.rep('A long prompt. ', 20) },
                        { id = 'b', label = '2/2', summary = 'Short.' },
                    }, select = 'pick', side = 'left', labels = 'hover', dates = false,
                    preview = true, spread = 0, tick_width = 6, width = 60, height = 228,
                    inset = 100, card_width = 320, summary_lines = 8, emphasis = 'summary',
                },
                ui.row { class = 'beside', msg = 'beside', width = 300, height = 228 },
            },
            ui.row { height = 900, shrink = false },
        })
    end,
}
"#,
    );
    let start = window.bounds("revision-timeline");
    let at = |x, y| point(start.left() + px(x), start.top() + px(y));
    // The card opens over the row beside the ruler, which keeps its clicks.
    window
        .cx
        .simulate_mouse_move(at(10.0, 107.0), None, Modifiers::none());
    window.settle();
    window.click_at(at(200.0, 107.0));
    assert_eq!(window.log(), "|beside");
    let mut wheel = |y| {
        window.cx.simulate_event(ScrollEvent {
            position: at(10.0, y),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
        window.settle();
        window.bounds("revision-timeline").top()
    };
    assert_eq!(wheel(107.0), start.top(), "the rail keeps the wheel");
    assert!(
        wheel(20.0) < start.top(),
        "the room for the card leaves it to what is around"
    );
}

/// The cursor check runs before paint replaces the ticks, so a shorter list
/// under a resting pointer must not be read at the longer one's indices.
#[gpui_kit::test]
fn revision_timeline_shrinking_entries_drops_painted_ticks(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function()
        return { log = '', entries = {
            { id = 'a', day = 'Today', label = 'First' },
            { id = 'b', day = 'Today', label = 'Second' },
            { id = 'c', day = 'Today', label = 'Third' },
        } }
    end,
    update = function(state, msg)
        state.entries = { state.entries[1] }
        logged(state, msg.revision)
    end,
    view = function(state)
        return shell(state, ui.revision_timeline {
            id = 'rail', entries = state.entries, select = 'pick', side = 'left',
            dates = true, preview = true, width = 160, height = 180,
        })
    end,
}
"#,
    );
    let bounds = window.bounds("revision-timeline");
    let tick = point(bounds.left() + px(10.0), bounds.center().y);
    window.click_at(tick);
    window.settle();
    assert_eq!(window.log(), "|b");
    window.click_at(tick);
    assert_eq!(window.log(), "|b|a");
}
