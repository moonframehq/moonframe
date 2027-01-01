//! Current-clip list replay through the real headless app. The eager switch
//! and observations are local to the test thread and absent from normal builds.
use {
    super::{Window, open},
    gpui_kit::{TestAppContext, point, px},
    moonframe_core::{Action, Data, SHELL},
    std::{
        cell::{Cell, RefCell},
        time::{Duration, Instant},
    },
};

type Draw = (usize, usize, bool);

thread_local! {
    static EAGER: Cell<bool> = const { Cell::new(false) };
    static DRAWS: RefCell<Vec<Draw>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn eager() -> bool {
    EAGER.get()
}

pub(crate) fn record(built: usize, native: usize, clipped: bool) {
    DRAWS.with_borrow_mut(|draws| draws.push((built, native, clipped)));
}

fn take() -> Vec<Draw> {
    DRAWS.take()
}

const FEED: &str = r#"
return mod {
    init = function() return { log = "", height = 100 } end,
    update = function(state, msg)
        if type(msg) == "number" then state.height = msg
        elseif msg == "jump" then state.to = { y = 8005, seq = 1 }
        else logged(state, msg) end
    end,
    view = function(state)
        return shell(state, ui.column { class = "clip", height = state.height,
            ui.list { id = "feed", count = 1000, row_height = 20, scroll_to = state.to,
                row = function(i)
                    return ui.row { class = `item-{i}`, key = `id-{i}`, height = 20,
                        msg = `click-{i}`, ui.text { `Row {i}` }, ui.spacer(), ui.text "Value" }
                end,
            },
        })
    end,
}
"#;

// Discard earlier frames, send the change and inspect the first resulting
// draw, before the test harness settles or forces any retry.
fn change(window: &mut Window<'_>, msg: Data, visible: usize) {
    take();
    let app = window.app.clone();
    window.cx.update(|win, cx| {
        app.update(cx, |app, cx| {
            app.dispatch(SHELL, &Action::Send { to: None, msg }, win, cx);
        });
    });
    window.cx.run_until_parked();
    let draws = take();
    let &(built, native, clipped) = draws.first().expect("first draw");
    assert_eq!(clipped, !eager(), "{draws:?}");
    assert_eq!(
        native,
        if eager() {
            built
        } else {
            visible
        },
        "{draws:?}"
    );
}

#[gpui_kit::test]
fn first_resize_jump_and_click_match_eager(cx: &mut TestAppContext) {
    for eager in [true, false] {
        EAGER.set(eager);
        let mut window = open(cx, FEED);
        let size = window.cx.update(|w, _| w.viewport_size());
        let top = window.bounds("clip").top();
        change(&mut window, Data::Integer(200), 10);
        let tenth = window.bounds("item-10");
        assert_eq!(tenth.top(), top + px(180.));
        window.click_at(tenth.center());
        assert_eq!(window.log(), "|click-10");
        change(&mut window, Data::Integer(73), 4);
        assert_eq!(window.bounds("item-4").top(), top + px(60.));
        window.click_at(tenth.center());
        assert_eq!(window.log(), "|click-10");
        change(&mut window, Data::Integer(200), 10);
        assert_eq!(window.bounds("item-10"), tenth);
        assert_eq!(window.cx.update(|w, _| w.viewport_size()), size);
        change(&mut window, Data::String("jump".into()), 11);
        assert_eq!(window.bounds("item-401").top(), top - px(5.));
        assert_eq!(window.bounds("item-411").top(), top + px(195.));
        window.click_at(point(tenth.center().x, top + px(198.)));
        assert_eq!(window.log(), "|click-10|click-411");
    }
    EAGER.set(false);
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
fn accessibility_activation_keeps_the_buffered_buttons(cx: &mut TestAppContext) {
    let mut window = open(cx, FEED);
    assert_eq!(take().last(), Some(&(64, 5, true)));
    window.cx.simulate_accessibility_activation();
    window.settle();
    assert_eq!(take().last(), Some(&(64, 64, false)));
    window.cx.update(|w, _| {
        assert!(w.is_a11y_active());
        assert!(w.debug_a11y_tree_json().unwrap().contains("Row 64"));
    });
}

#[gpui_kit::test]
fn ancestor_clip_and_inspection(cx: &mut TestAppContext) {
    let source = FEED
        .replace(
            "height = state.height,",
            "height = 73, style = { clip = true },",
        )
        .replace(
            "count = 1000,",
            "count = 1000, height = 200, shrink = false,",
        );
    let mut window = open(cx, &source);
    assert_eq!(take().last(), Some(&(64, 4, true)));
    assert!(!window.shows("item-5"));
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.toggle_inspect(cx));
    window.settle();
    assert_eq!(take().last(), Some(&(64, 64, false)));
}

/// Alternate order to reduce bias from the other builds on the machine.
/// Same binary, app, typed rows, data and viewport for both modes.
#[gpui_kit::test]
#[ignore = "paired frame benchmark"]
fn paired_frames(cx: &mut TestAppContext) {
    let window = open(cx, FEED);
    let mut samples = [Vec::new(), Vec::new()];
    for pair in 0..55 {
        for mode in [pair % 2, 1 - pair % 2] {
            EAGER.set(mode == 0);
            take();
            let elapsed = window.cx.update(|win, cx| {
                let start = Instant::now();
                win.refresh();
                win.draw(cx).clear(cx);
                start.elapsed()
            });
            let draws = take();
            assert_eq!(
                draws.first(),
                Some(&if eager() {
                    (64, 64, false)
                } else {
                    (64, 5, true)
                })
            );
            if pair >= 5 {
                samples[mode].push(elapsed);
            }
        }
    }
    EAGER.set(false);
    for (name, mut times) in ["eager", "clip"].into_iter().zip(samples) {
        times.sort();
        let percentile = |n: usize| -> Duration { times[(times.len() * n).div_ceil(100) - 1] };
        println!(
            "{name} n={} median={:?} p95={:?}",
            times.len(),
            percentile(50),
            percentile(95)
        );
    }
}

const LIST: &str = r#"
return mod {
    init = function() return { log = "", removed = false } end,
    update = function(state, msg)
        logged(state, msg)
        if msg == "drop" then state.removed = true end
    end,
    styles = { [".leaves"] = { transition = "slide 10s linear" } },
    view = function(state)
        return shell(state, ui.column {
            ui.row { class = "drop", msg = "drop", ui.text "Drop" },
            ui.column { class = "box", height = 100,
                ui.list { count = if state.removed then 63 else 64, row_height = 20,
                    row = function(i)
                        if state.removed and i >= 2 then i += 1 end
                        EXTRA
                        return ui.row { class = `item-{i}`, key = `key-{i}`, height = 20,
                            msg = `click-{i}`, ui.text "plain" }
                    end,
                },
            },
        })
    end,
}
"#;

fn check(case: &str, expected: bool) {
    let entries = take();
    assert!(!entries.is_empty(), "{case}");
    for (built, native, late) in &entries {
        assert_eq!(*late, expected, "{case} {entries:?}");
        assert!(*built >= 63);
        assert_eq!(
            *native,
            if expected {
                5
            } else {
                *built
            }
        );
    }
}

#[gpui_kit::test]
fn a_focused_descendant_keeps_keys_outside_the_clip(cx: &mut TestAppContext) {
    let mut window = open(cx, &LIST.replace("EXTRA", r#"
        if i == 40 then
            return ui.row { height = 20,
                ui.row { class = "focus", height = 20, keys = { right = "keep" }, ui.text "Focus" } }
        end"#));
    check("offscreen-keys", false);
    window.wheel("box", 760.);
    window.click("focus");
    window.wheel("box", -760.);
    assert_eq!(window.bounds("item-1").top(), window.bounds("box").top());
    window.keys("right");
    assert_eq!(window.log(), "|keep");
    check("focused-away", false);
}

#[gpui_kit::test]
fn removing_the_only_animated_row_still_draws_its_exit(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        &LIST.replace(
            "EXTRA",
            r#"
        if i == 2 then
            return ui.row { class = "second leaves", key = "key-2", height = 20, ui.text "Two" }
        end"#,
        ),
    );
    check("transition", false);
    let first = window.bounds("item-1").top();
    window.click("drop");
    assert_eq!(window.bounds("second").top(), first + px(20.));
    assert!(window.bounds("item-3").top() > first + px(30.));
    check("leaving", false);
}

#[gpui_kit::test]
fn buffered_rows_are_checked_before_culling(cx: &mut TestAppContext) {
    for (case, extra) in [
        ("plain", ""),
        (
            "nested-key",
            r#"if i == 64 then return ui.row { ui.row { key = "nested" } } end"#,
        ),
        (
            "fly",
            r#"if i == 64 then return ui.row { fly = "row" } end"#,
        ),
        (
            "state",
            r#"if i == 64 then return ui.text { "text", state = "active" } end"#,
        ),
        (
            "scroll",
            "if i == 64 then return ui.column { scroll = true } end",
        ),
        (
            "input",
            r#"if i == 64 then return ui.input { id = "draft", change = "typed" } end"#,
        ),
        (
            "snapshot-cap",
            r#"
            local children = {}
            for j = 1, 33 do table.insert(children, ui.spacer()) end
            if i > 1 then return ui.row { table.unpack(children) } end"#,
        ),
        (
            "payload",
            r#"if i == 64 then return ui.text { string.rep("x", 140000) } end"#,
        ),
        (
            "structured",
            r#"if i == 64 then return ui.row { msg = { tag = "go" } } end"#,
        ),
        ("variable", ""),
    ] {
        let mut source = LIST.replace("EXTRA", extra);
        if case == "variable" {
            source = source.replace(
                "row_height = 20",
                "row_height = function(i) return if i == 64 then 40 else 20 end",
            );
        }
        let mut window = open(cx, &source);
        window.click("item-1");
        assert_eq!(window.log(), "|click-1", "{case}");
        check(case, case == "plain");
    }
}

#[gpui_kit::test]
fn repeated_mounts_exhaust_the_real_frame_budget(cx: &mut TestAppContext) {
    // Each list charges 64 * (one row + 30 children) = 1,984. Mounts 1..25
    // fit. The 26th must run eager to issue the diagnostic and the 27th
    // should never reach List::draw, even when only a single row shows.
    let dir = crate::e2e::folder(
        r#"
return mod {
    view = function()
        local panes = {}
        for i = 1, 27 do table.insert(panes, ui.mount "pane") end
        return ui.column { gap = "none", table.unpack(panes) }
    end,
}
"#,
    );
    let path = dir.path().join("mods/pane");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(
        path.join("main.luau"),
        r#"
return mod {
    view = function()
        return ui.list { count = 64, height = 20, row_height = 20,
            row = function(i)
                local children = {}
                for j = 1, 30 do table.insert(children, ui.spacer()) end
                return ui.row { height = 20, table.unpack(children) }
            end,
        }
    end,
}
"#,
    )
    .unwrap();
    let window = crate::e2e::open_in(cx, dir);
    take();
    window.cx.update(|window, _| window.refresh());
    window.cx.run_until_parked();
    let entries = take();
    let late = entries.iter().filter(|e| e.2).count();
    assert_eq!(entries.len(), 26, "{entries:?}");
    assert_eq!(late, 25);
    assert!(entries.iter().all(|(built, native, deferred)| *built == 64
        && if *deferred {
            *native <= 1
        } else {
            *native == *built
        }));
}

/// An agent's glow asks for the place of one element: only a list that has it
/// builds every row for that.
#[cfg(any(feature = "acp", feature = "chat"))]
#[gpui_kit::test]
fn only_the_list_with_what_glows_builds_its_rows(cx: &mut TestAppContext) {
    let source = FEED
        .replace("return mod {", "return mod { agents = { view = true },")
        .replace(
            "ui.list {",
            "ui.button { \"Outside\", msg = \"outside\" }, ui.list {",
        );
    let mut window = open(cx, &source);
    let app = window.app.clone();
    for (name, whole) in [("Outside", false), ("Row 2 Value", true)] {
        let reference = window.reference("button", name);
        let seen = window.cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.agent_points("glows", (SHELL, &reference), None, cx)
            })
        });
        window.settle();
        assert_eq!(seen.unwrap().unwrap().try_recv(), Ok(true), "{name}");
        take();
        window.cx.update(|window, cx| {
            app.update(cx, |_, cx| cx.notify());
            window.refresh();
        });
        window.settle();
        let &(_, _, clipped) = take().last().expect("a frame");
        assert_eq!(clipped, !whole, "{name}");
    }
}
