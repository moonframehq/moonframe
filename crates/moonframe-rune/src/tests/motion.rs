//! Follow one real click through the displayed fills of four Luau rows.
mod identity;

use crate::tests::{folder, open, rect_of};

const SOURCE: &str = r##"
return mod {
    styles = {
        [".signal"] = { background = "#ff00ff" },
        [".signal:on"] = { background = "#00ff00" },
        [".instant"] = { transition = "none" },
        [".moving"] = { transition = "fade 300ms" },
    },
    init = function() return { on = false } end,
    update = function(state, msg) state.on = msg == "go" end,
    view = function(state)
        local phase = if state.on then "on" else "off"
        return ui.column {
            ui.row { key = "instant", class = "signal instant", state = phase, height = 40, msg = "go",
                ui.row { key = "child", class = "signal moving", state = phase, width = 40, height = 40 },
            },
            ui.row { key = "zero", class = "signal", style = { transition = "fade 0ms" }, state = phase, height = 40 },
            ui.row { key = "default", class = "signal", state = phase, height = 40 },
        }
    end,
}
"##;

#[test]
fn explicit_no_transition_changes_the_fill_without_stopping_other_rows() {
    let dir = folder(SOURCE);
    let mut window = open(dir.path());
    let [x, y, w, h] = rect_of(&window, |el| {
        el.key.as_deref().is_some_and(|k| k.ends_with("/:instant"))
    });
    let mut samples = Vec::new();
    for frame in 0..=120 {
        if frame == 1 {
            window.pointer_down(x + w / 2., y + h / 2.);
            window.pointer_up(x + w / 2., y + h / 2.);
        }
        window.frame(1. / 120.);
        let elements = window.elements();
        samples.push(["/:instant", "/:zero", "/:default", "/:child"].map(|id| {
            let row = elements
                .iter()
                .find(|el| el.key.as_deref().is_some_and(|k| k.ends_with(id)))
                .expect("row");
            row.fill.premul_srgb(1.).map(|v| (v * 255.).round() as u8)
        }));
    }
    println!("ROW_FILLS {}", serde_json::to_string(&samples).unwrap());
    let green = [0, 255, 0, 255];
    assert_eq!(samples[0], [[255, 0, 255, 255]; 4]);
    assert_eq!(samples[120], [green; 4]);
    assert_eq!(samples[1][..2], [green; 2]);
    for index in [2, 3] {
        assert!(
            samples
                .iter()
                .any(|frame| (1..255).contains(&frame[index][1]))
        );
    }
}

#[test]
fn zero_animation_speed_lands_default_and_explicit_fills_on_the_click() {
    let dir = folder(SOURCE);
    std::fs::write(
        dir.path().join("style.luau"),
        "return style { animation_speed = 0 }",
    )
    .unwrap();
    let mut window = open(dir.path());
    let [x, y, w, h] = rect_of(&window, |el| {
        el.key.as_deref().is_some_and(|k| k.ends_with("/:instant"))
    });
    window.pointer_down(x + w / 2., y + h / 2.);
    window.pointer_up(x + w / 2., y + h / 2.);
    let mut active = 0;
    let mut first = Vec::new();
    for frame in 0..60 {
        active += usize::from(window.frame(1. / 60.));
        if frame == 0 {
            for id in ["/:instant", "/:zero", "/:default", "/:child"] {
                let elements = window.elements();
                let row = elements
                    .iter()
                    .find(|el| el.key.as_deref().is_some_and(|k| k.ends_with(id)))
                    .expect("row");
                first.push(row.fill.premul_srgb(1.).map(|v| (v * 255.).round() as u8));
            }
        }
    }
    println!("NO_MOTION active={active} first={first:?}");
    assert_eq!(first, [[0, 255, 0, 255]; 4]);
    assert_eq!(active, 0);
}
