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
fn revision_timeline_empty_chat_rail_waits_for_a_prompt(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = "", full = false } end,
    update = function(state, msg)
        if msg == "toggle" then state.full = not state.full
        else logged(state, msg.revision) end
    end,
    view = function(state)
        return shell(state, ui.column {
            ui.row { class = "toggle", msg = "toggle", ui.text "Toggle" },
            ui.revision_timeline {
                entries = if state.full then { { id = "a", label = "Prompt" } } else {},
                side = "left", labels = "hover", preview = true, select = "pick",
                width = 200, height = 120,
            },
        })
    end,
}
"#,
    );
    assert!(!window.shows("revision-timeline"));
    window.click("toggle");
    let bounds = window.bounds("revision-timeline");
    window.click_at(point(bounds.left() + px(10.0), bounds.center().y));
    assert_eq!(window.log(), "|a");
    window.click("toggle");
    assert!(!window.shows("revision-timeline"));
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

/// The pointer is checked against the last painted ticks before the shorter
/// list is painted, here with the pointer still and the list cut by a key.
#[gpui_kit::test]
fn revision_timeline_list_cut_by_a_key_under_a_resting_pointer(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
local entries = {}
for i = 1, 6 do
    table.insert(entries, { id = `r{i}`, day = `Day {i}`, label = `Turn {i}` })
end
return mod {
    init = function() return { log = '', entries = entries } end,
    update = function(state, msg)
        state.selected = msg.revision
        if msg.revision == 'r6' then state.entries = { entries[1], entries[2] } end
        logged(state, msg.revision)
    end,
    view = function(state)
        return shell(state, ui.revision_timeline {
            entries = state.entries, selected = state.selected, select = 'pick',
            side = 'left', dates = true, preview = true, width = 160, height = 180,
        })
    end,
}
"#,
    );
    let bounds = window.bounds("revision-timeline");
    window.click_at(point(bounds.left() + px(10.0), bounds.top() + px(22.0)));
    assert_eq!(window.log(), "|r1");
    window.keys("end");
    window.settle();
    assert_eq!(window.log(), "|r1|r6");
    window.click_at(point(bounds.left() + px(10.0), bounds.bottom() - px(22.0)));
    assert_eq!(window.log(), "|r1|r6|r2", "the new ticks are the targets");
}

/// A pointer parked above a `preview = true` rail is outside its bounds and
/// must not be treated as over the rail when entries change.
#[gpui_kit::test]
fn revision_timeline_preview_ignores_pointer_outside_bounds(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
local entries = {
    { id = 'r1', day = 'Day 1', label = 'First' },
    { id = 'r2', day = 'Day 2', label = 'Second' },
    { id = 'r3', day = 'Day 3', label = 'Third' },
}
return mod {
    init = function() return { log = '', selected = 'r1', entries = entries } end,
    update = function(state, msg)
        if msg == 'trim' then
            state.entries = { entries[1], entries[2] }
            logged(state, 'trim')
        elseif type(msg) == 'table' and msg.msg == 'pick' then
            state.selected = msg.revision
            logged(state, msg.revision)
        end
    end,
    view = function(state)
        return shell(state, ui.column {
            ui.row { class = 'trim', msg = 'trim', ui.text 'Trim' },
            ui.revision_timeline {
                entries = state.entries, selected = state.selected, select = 'pick',
                side = 'left', dates = true, preview = true, width = 200, height = 180,
            },
        })
    end,
}
"#,
    );
    let bounds = window.bounds("revision-timeline");
    // Park the pointer above the timeline in the rail's X band and trigger an update.
    window.cx.simulate_mouse_move(
        point(
            bounds.left() + px(10.0),
            (bounds.top() - px(8.0)).max(px(1.0)),
        ),
        None,
        Modifiers::none(),
    );
    window.click("trim");
    window.settle();
    assert_eq!(window.log(), "|trim");
    // Moving into the preview card zone must still exclude selection.
    window.click_at(point(bounds.right() - px(10.0), bounds.center().y));
    assert_eq!(window.log(), "|trim");
    // Clicking the rail itself still selects cleanly.
    window.click_at(point(bounds.left() + px(10.0), bounds.bottom() - px(22.0)));
    assert_eq!(window.log(), "|trim|r2");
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
    let card = visible_card(&mut window, 320.0).expect("floating preview");
    assert!(card.right() > start.right());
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

/// Measure the visible part of a card with the requested width.
fn visible_card(window: &mut Window<'_>, width: f32) -> Option<Bounds<Pixels>> {
    window.cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|q| q.bounds.size.width.0 == width * scale && q.border_widths.top.0 > 0.0)
            .map(|q| {
                q.bounds
                    .intersect(&q.content_mask.bounds)
                    .map(|v| px(v.0 / scale))
            })
            .reduce(|a, b| a.union(&b))
    })
}

#[gpui_kit::test]
fn revision_timeline_floating_preview_respects_a_scrolling_parent(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = '' } end,
    update = function() end,
    view = function(state)
        return shell(state, ui.column { height = 48, scroll = 'y', gap = 'none',
            ui.revision_timeline {
                entries = { { id = 'a', label = 'First', summary = 'No room for this.' } },
                selected = 'a', side = 'left', labels = 'active', dates = false,
                preview = true, width = 60, height = 80, card_width = 240,
            },
            ui.row { height = 900, shrink = false },
        })
    end,
}
"#,
    );
    window.settle();
    let start = window.bounds("revision-timeline");
    let card = visible_card(&mut window, 240.0).expect("visible tick has a card");
    assert_eq!(card.size.height, px(34.0), "only the header fits");
    assert!(card.top() >= start.top() && card.bottom() <= start.top() + px(48.0));
    window.cx.simulate_event(ScrollEvent {
        position: start.origin + point(px(120.0), px(20.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-50.0))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    window.settle();
    assert!(window.bounds("revision-timeline").center().y < start.top());
    assert!(visible_card(&mut window, 240.0).is_none());
}

#[gpui_kit::test]
fn revision_timeline_clearing_entries_drops_painted_ticks(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = '', entries = { { id = 'a', day = 'Today', label = 'First' } } } end,
    update = function(state, msg)
        state.entries = {}
        logged(state, msg.revision)
    end,
    view = function(state)
        return shell(state, ui.revision_timeline {
            id = 'rail', entries = state.entries, select = 'pick', side = 'left',
            preview = true, width = 160, height = 180,
        })
    end,
}
"#,
    );
    let bounds = window.bounds("revision-timeline");
    let tick = point(bounds.left() + px(10.0), bounds.center().y);
    window.click_at(tick);
    window.click_at(tick);
    assert_eq!(window.log(), "|a");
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

fn floating_rail(container: &str) -> String {
    r#"
return mod {
    view = function()
        local rail = ui.revision_timeline {
            entries = { { id = 'a', label = 'First', summary = 'A preview.' } },
            selected = 'a', labels = 'active', side = 'left', tick_width = 6,
            preview = true, width = 60, height = 160, card_width = 200,
        }
        return CONTAINER
    end,
}
"#
    .replace("CONTAINER", container)
}

#[gpui_kit::test]
fn revision_timeline_floating_card_paints_after_its_layer(cx: &mut TestAppContext) {
    // Make the sheet holding the rail red and the later overlay green. Both
    // must cover the card's center for the paint order check to be meaningful.
    let popover = "ui.popover { open = true, width = 280, side = 'bottom', style = { background = '#ff0000' }, ui.text 'Here', content = rail }";
    let overlay = "ui.overlay { open = true, width = 300, height = 220, style = { background = '#ff0000' }, content = rail }";
    let nested =
        format!("ui.overlay {{ open = true, width = 340, height = 320, content = {popover} }}");
    for host in [popover, overlay, &nested] {
        let scene = format!(
            "ui.column {{ {host}, ui.overlay {{ open = true, width = 2000, height = 2000,
                style = {{ background = '#00ff00' }}, content = ui.text 'Later' }} }}"
        );
        let dir = folder(&floating_rail(&scene));
        std::fs::write(
            dir.path().join("style.luau"),
            "return style { animation_speed = 0 }",
        )
        .unwrap();
        let mut window = open_in(cx, dir);
        let bounds = visible_card(&mut window, 200.0).expect("floating card");
        window.cx.update(|window, _| {
            let scale = window.scale_factor();
            let at = bounds.center().scale(scale);
            // GPUI returns quads in draw order, including quads batched at
            // the same priority. Ignore any clipped away at this point.
            let quads: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|q| q.bounds.contains(&at) && q.content_mask.bounds.contains(&at))
                .collect();
            let sheet = |rgb| {
                quads
                    .iter()
                    .position(|q| q.background.as_solid() == Some(gpui_kit::rgb(rgb).into()))
            };
            let below = sheet(0xff0000).expect("host under the card");
            // GPUI can split the border from the fill. The center belongs
            // to the fill, which keeps the full bounds of the card.
            let card = quads
                .iter()
                .position(|q| q.bounds == bounds.scale(scale))
                .expect("card at its center");
            let above = sheet(0x00ff00).expect("later overlay over the card");
            assert!(
                below < card && card < above,
                "{host}: host {below}, card {card}, later overlay {above}"
            );
        });
    }
}

#[gpui_kit::test]
fn revision_timeline_card_respects_host_bounds_and_menus(cx: &mut TestAppContext) {
    use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, div};

    struct Host(Entity<crate::app::MainWindow>);
    impl Render for Host {
        fn render(&mut self, _: &mut gpui_kit::Window, _: &mut Context<Self>) -> impl IntoElement {
            crate::render::confine(
                div()
                    .w(px(150.))
                    .h(px(220.))
                    .child(self.0.clone())
                    .into_any_element(),
            )
        }
    }

    let dir = folder(&floating_rail("rail"));
    let mut window = open_with_root(
        cx,
        Workspace::open(dir.path(), false),
        dir,
        Registry::default(),
        Natives::default(),
        |main, win, cx| Root::new(cx.new(|_| Host(main)), win, cx),
    );
    window.settle();
    let (id, area) = window
        .cx
        .update(|win, _| (win.window_handle().window_id(), crate::render::area(win)));
    // 150 minus the 36px anchor (8 + 16 + 12) and 6px outer gap.
    let card = visible_card(&mut window, 108.0).expect("fit the host, not the entire window");
    assert_eq!(card.right(), area.right() - px(6.));
    crate::render::flatten(id, true);
    window.settle();
    assert!(visible_card(&mut window, 108.0).is_none());
    crate::render::unconfine(id);
}

/// Frame render cost of empty and populated `ui.revision_timeline` rails:
///
///   cargo test --release --locked -p moonframe --lib --no-default-features --features markdown \
///     e2e::revision_timeline::revision_timeline_frame_cost -- --ignored --nocapture
#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn revision_timeline_frame_cost(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};

    let harness = |entries: &str, side: &str, labels: &str, preview: bool| {
        format!(
            r#"
local entries = {entries}
return mod {{
    init = function() return {{ turn = 0 }} end,
    update = function(state) state.turn += 1 end,
    view = function(state)
        return ui.row {{
            gap = "normal",
            ui.revision_timeline {{
                entries = entries,
                side = "{side}",
                labels = "{labels}",
                preview = {preview},
                select = "pick",
                width = 200,
                height = 240,
            }},
            ui.text {{ `Turn {{state.turn}}` }},
        }}
    end,
}}
"#
        )
    };
    let populated = "(function() local t = {} for i = 1, 40 do t[i] = { id = `p{i}`, label = `Prompt {i}` } end return t end)()";
    for (name, script) in [
        ("empty hover rail", harness("{}", "left", "hover", true)),
        ("empty none rail", harness("{}", "left", "none", false)),
        ("empty all rail", harness("{}", "right", "all", false)),
        (
            "populated hover rail (40)",
            harness(populated, "left", "hover", true),
        ),
    ] {
        let window = open(cx, &script);
        let mut frames: Vec<Duration> = Vec::with_capacity(200);
        for turn in 0..220 {
            window
                .app
                .update(window.cx, |app, cx| app.deliver("shell", "turn".into(), cx));
            let frame = window.cx.update(|window, cx| {
                let start = Instant::now();
                window.refresh();
                window.draw(cx).clear(cx);
                start.elapsed()
            });
            if turn >= 20 {
                frames.push(frame);
            }
        }
        frames.sort_unstable();
        let median = frames[frames.len() / 2];
        let p95 = frames[(frames.len() * 95) / 100];
        println!("{name}: median={median:?} p95={p95:?}");
    }
}
