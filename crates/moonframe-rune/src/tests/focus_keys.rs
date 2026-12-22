//! Focused stack shortcuts through Rune's pointer and key event dispatch.
mod cost;
mod review_focus;

use {
    crate::{
        Ui,
        tests::{click_at, folder, logged, open, rect_of, settle},
    },
    rune::{Key, KeyEvent, Mods, Runtime},
};

const STACKS: &str = r#"
return mod {
    keys = { right = "page", down = "fallback" },
    init = function() return { log = "" } end,
    update = function(state, msg)
        state.log ..= if type(msg) == "table" then msg.msg else msg
    end,
    view = function(state)
        return ui.column {
            ui.text { "log:" .. state.log },
            ui.column {
                keys = { right = "outer", left = "left", up = "wrong" },
                ui.text { "Outside row" },
                ui.row {
                    keys = { right = "inner" }, once = { "right" },
                    ui.text { "Inside row" },
                },
                ui.input { id = "field", keys = { up = "field" } },
            },
        }
    end,
}
"#;

fn event(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods::default(),
    }
}

fn press(window: &mut Runtime<Ui>, key: Key) {
    window.key(event(key));
    settle(window);
}

fn click(window: &mut Runtime<Ui>, label: &str) {
    let rect = rect_of(window, |e| e.text.as_deref() == Some(label));
    click_at(window, rect);
}

#[test]
fn focus_routes_inside_out_and_keeps_field_keys_private() {
    let dir = folder(STACKS);
    let mut window = open(dir.path());
    window.on_key = Some(crate::on_key);
    window.poll = Some(crate::poll);
    press(&mut window, Key::Right);
    assert_eq!(logged(&window), "page");
    click(&mut window, "Inside row");
    press(&mut window, Key::Right);
    window.repeat_key(event(Key::Right));
    settle(&mut window);
    assert_eq!(logged(&window), "pageinner");
    press(&mut window, Key::Left);
    window.repeat_key(event(Key::Left));
    settle(&mut window);
    press(&mut window, Key::Down);
    assert_eq!(logged(&window), "pageinnerleftleftfallback");
    click(&mut window, "Outside row");
    press(&mut window, Key::Right);
    assert_eq!(logged(&window), "pageinnerleftleftfallbackouter");
    let field = rect_of(&window, |e| e.role == "textbox");
    click_at(&mut window, field);
    press(&mut window, Key::Up);
    assert_eq!(logged(&window), "pageinnerleftleftfallbackouterfield");
}

#[test]
fn tab_skips_stack_handlers_and_reaches_the_field() {
    let dir = folder(STACKS);
    let mut window = open(dir.path());
    window.on_key = Some(crate::on_key);
    press(&mut window, Key::Tab);
    assert!(
        window
            .elements()
            .iter()
            .any(|e| e.role == "textbox" && e.focused)
    );
}

#[test]
fn overlay_wins_over_focused_stack() {
    let dir = folder(
        r#"
return mod {
    init = function() return { log = "" } end,
    update = function(state, msg) state.log ..= msg end,
    view = function(state)
        return ui.column {
            ui.text { "log:" .. state.log },
            ui.overlay {
                open = true, keys = { right = "layer" },
                content = ui.row {
                    keys = { right = "wrong", left = "stack" },
                    ui.text { "Dialog" },
                },
            },
        }
    end,
}
"#,
    );
    let mut window = open(dir.path());
    window.on_key = Some(crate::on_key);
    window.poll = Some(crate::poll);
    click(&mut window, "Dialog");
    press(&mut window, Key::Right);
    press(&mut window, Key::Left);
    assert_eq!(logged(&window), "layerstack");
}
