//! `ui.progress`: smooth determinate easing with zero idle frames, continuous
//! indeterminate sweep when busy, and static fallback when animations are off.

use super::*;

const PROGRESS_MOD: &str = r#"
return mod {
    init = function() return { value = 0.2, busy = false, log = "" } end,
    update = function(state, msg)
        if msg == "jump" then
            state.value = 0.9
            logged(state, "jump")
        elseif msg == "busy" then
            state.busy = not state.busy
            logged(state, "busy")
        end
    end,
    view = function(state)
        return shell(state, ui.column {
            gap = "normal",
            ui.progress {
                class = "styled-progress",
                value = if state.busy then nil else state.value,
                busy = state.busy,
                width = 240,
                height = 6,
                style = { background = "accent/18", gradient = "90deg, #6366f1, #3b82f6", radius = 999 },
            },
            ui.row { class = "jump", msg = "jump", ui.text "Jump" },
            ui.row { class = "busy", msg = "busy", ui.text "Busy" },
        })
    end,
}"#;

#[gpui_kit::test]
fn determinate_progress_starts_settled_and_indeterminate_sweeps(cx: &mut TestAppContext) {
    let mut window = open(cx, PROGRESS_MOD);
    assert!(window.shows("styled-progress"));
    // Drain any initial post-open frames: a newly mounted determinate bar
    // starts at its target and asks for zero idle frames.
    window
        .cx
        .update(|window, cx| window.simulate_next_frame(cx));
    window.cx.run_until_parked();
    assert_eq!(
        window
            .cx
            .update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "settled determinate progress bar must not schedule idle frames"
    );

    // Changing the value starts the spring, scheduling animation frames.
    window.click("jump");
    assert_eq!(window.log(), "|jump");
    let scheduled = window
        .cx
        .update(|window, cx| window.simulate_next_frame(cx));
    window.cx.run_until_parked();
    assert!(
        scheduled > 0,
        "updating determinate value should animate smoothly across frames"
    );

    // Toggling busy starts the continuous indeterminate sweep.
    window.click("busy");
    assert_eq!(window.log(), "|jump|busy");
    let scheduled = window
        .cx
        .update(|window, cx| window.simulate_next_frame(cx));
    window.cx.run_until_parked();
    assert!(
        scheduled > 0,
        "indeterminate busy progress bar should animate across frames"
    );
}

#[gpui_kit::test]
fn progress_stops_animating_when_animation_speed_is_zero(cx: &mut TestAppContext) {
    let dir = folder(PROGRESS_MOD);
    std::fs::write(
        dir.path().join("style.luau"),
        "return style { animation_speed = 0 }",
    )
    .unwrap();
    let mut window = open_in(cx, dir);
    window.click("busy");
    window
        .cx
        .update(|window, cx| window.simulate_next_frame(cx));
    window.cx.run_until_parked();
    assert_eq!(
        window
            .cx
            .update(|window, cx| window.simulate_next_frame(cx)),
        0,
        "indeterminate progress bar must draw statically when animation_speed = 0"
    );
}
