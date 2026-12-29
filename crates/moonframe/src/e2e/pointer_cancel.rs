//! The mic's named outer click target and its pointer-driven child.
use {super::*, gpui_kit::MouseButton};

const PRESS: &str = r#"
return mod {
    init = function() return { log = "" } end,
    update = function(state, msg)
        if type(msg) == "string" then
            logged(state, msg)
        elseif msg.button == "left" then
            logged(state, if msg.cancelled then "cancel" else msg.phase)
        end
    end,
    view = function(state)
        return shell(state, ui.row { msg = "activate", tooltip = "Speak",
            ui.row { class = "mic", width = 26, height = 26,
                pointer = { cancel_on_loss = true }, ui.text "Mic" },
        })
    end,
}
"#;

#[gpui_kit::test]
fn a_lost_press_cancels_once_and_clicks_do_not_double_send(cx: &mut TestAppContext) {
    let mut window = open(cx, PRESS);
    window.cx.update(|win, _| win.activate_window());
    window.cx.simulate_accessibility_activation();
    window.settle();
    window.cx.update(|win, _| {
        let tree: serde_json::Value =
            serde_json::from_str(&win.debug_a11y_tree_json().unwrap()).unwrap();
        assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
            let aria = &node["aria"];
            aria["label"] == "Speak"
                && aria["role"] == "Button"
                && aria["on_action"]
                    .as_array()
                    .is_some_and(|actions| actions.iter().any(|action| action == "Click"))
        }));
    });
    let mic = window.bounds("mic").center();
    let none = Modifiers::none();
    let left = MouseButton::Left;
    window.cx.simulate_mouse_move(mic, None, none);
    window.cx.simulate_click(mic, none);
    window.settle();
    assert_eq!(window.log(), "|down|up");

    window.cx.simulate_mouse_down(mic, left, none);
    window.settle();
    window.cx.simulate_mouse_move(mic, None, none);
    window.cx.simulate_mouse_up(mic, left, none);
    window.settle();
    assert_eq!(window.log(), "|down|up|down|cancel");

    window.cx.simulate_mouse_down(mic, left, none);
    window.settle();
    window.cx.simulate_mouse_down(mic, MouseButton::Right, none);
    window.cx.simulate_mouse_up(mic, MouseButton::Right, none);
    window.cx.simulate_mouse_up(mic, left, none);
    window.settle();
    assert_eq!(window.log(), "|down|up|down|cancel|down|cancel");

    window.cx.simulate_mouse_down(mic, left, none);
    window.settle();
    window.cx.deactivate_window();
    window.settle();
    assert_eq!(window.log(), "|down|up|down|cancel|down|cancel|down|cancel");
}
