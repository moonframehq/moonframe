//! A menu item checked by the shell's state follows that state whatever
//! changed it: a provider's data as much as a click.

use {
    super::*,
    moonframe_core::{Data, MenuEntry},
};

/// A shell whose View menu ticks "On" while the `mode` provider says so.
const SHELL: &str = r#"
return mod {
    init = function() return { log = "", mode = "off" } end,
    subscribe = { "provider/mode" },
    menus = { { title = "View", items = {
        { label = "On", msg = "on", checked = { mode = "on" } },
    } } },
    update = function(state, msg)
        if type(msg) == "table" and msg.topic then state.mode = msg.value end
    end,
    view = function(state) return shell(state, ui.text { state.mode }) end,
}"#;

fn checked(window: &mut Window<'_>) -> bool {
    window.app.read_with(window.cx, |app, _| {
        app.workspace
            .menus()
            .iter()
            .flat_map(|menu| &menu.items)
            .any(|entry| matches!(entry, MenuEntry::Item(item) if item.checked))
    })
}

#[gpui_kit::test]
fn a_providers_data_ticks_the_menu_at_once(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    assert!(!checked(&mut window));
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.published("mode", Data::from("on"), cx);
        // The bar was built again as the data came, not at the next click.
        assert!(!app.workspace.take_menus_changed());
    });
    assert!(checked(&mut window));
}

/// A shell whose text field has focus, and an item the bar does not list.
const HIDDEN: &str = r#"
return mod {
    init = function() return { log = "" } end,
    menus = { { title = "View", items = {
        { label = "Earlier", msg = "earlier", shortcut = "secondary-y", hidden = true },
    } } },
    update = function(state, msg)
        logged(state, msg)
    end,
    view = function(state) return shell(state, ui.input { id = "ask", focus = true }) end,
}"#;

#[gpui_kit::test]
fn a_hidden_items_key_runs_in_a_text_field(cx: &mut TestAppContext) {
    let mut window = open(cx, HIDDEN);
    let listed = window.app.read_with(window.cx, |app, _| {
        let menus = app.workspace.menus();
        menus
            .iter()
            .map(|menu| crate::actions::shell_items(menu).len())
            .sum::<usize>()
    });
    assert_eq!(listed, 0);
    let app = window.app.clone();
    let typing = window
        .cx
        .update(|window, cx| app.read(cx).inputs.any_focused(window, cx));
    assert!(typing);
    window.keys(if cfg!(target_os = "macos") {
        "cmd-y"
    } else {
        "ctrl-y"
    });
    assert_eq!(window.log(), "|earlier");
}
