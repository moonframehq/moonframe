//! The Edit menu's items act on the field that has focus, as a pick from
//! the menu dispatches them.

use {
    super::*,
    gpui_kit::{ClipboardItem, Menu, MenuItem},
};

const FIELD: &str = r##"
return mod {
	init = function()
		return { log = "", focus = false }
	end,
	update = function(state, msg)
		if msg == "focus" then
			state.focus = true
		elseif msg.msg == "typed" then
			logged(state, `typed {msg.value}`)
		end
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.row { class = "focus", msg = "focus", ui.text { "Write" } },
			ui.input { id = "note", change = "typed", focus = state.focus },
		})
	end,
}
"##;

/// Picks the item labelled `label` from the menu bar's Edit menu, as a
/// click on it does: its own action goes to the focused window.
fn pick(window: &mut Window<'_>, bar: &[Menu], label: &str) {
    let edit = bar
        .iter()
        .find(|menu| menu.name.as_ref() == crate::edit_menu::TITLE)
        .expect("the bar has an Edit menu");
    let action = edit
        .items
        .iter()
        .find_map(|item| match item {
            MenuItem::Action { name, action, .. } if name.as_ref() == label => {
                Some(action.boxed_clone())
            },
            _ => None,
        })
        .unwrap_or_else(|| panic!("the Edit menu has {label}"));
    window
        .cx
        .update(|window, cx| window.dispatch_action(action, cx));
    window.settle();
}

#[gpui_kit::test]
fn the_edit_menu_acts_on_the_focused_field(cx: &mut TestAppContext) {
    let bar = crate::actions::menus(&[]);
    let mut window = open(cx, FIELD);
    window.click("focus");
    window
        .cx
        .write_to_clipboard(ClipboardItem::new_string("acme".to_owned()));
    pick(&mut window, &bar, "Paste");
    assert!(window.log().ends_with("|typed acme"), "{}", window.log());
    pick(&mut window, &bar, "Select All");
    window
        .cx
        .write_to_clipboard(ClipboardItem::new_string(String::new()));
    pick(&mut window, &bar, "Copy");
    let copied = window.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("acme"));
    window
        .cx
        .write_to_clipboard(ClipboardItem::new_string(String::new()));
    pick(&mut window, &bar, "Cut");
    assert!(window.log().ends_with("|typed "), "{}", window.log());
    let copied = window.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("acme"));
    pick(&mut window, &bar, "Undo");
    assert!(window.log().ends_with("|typed acme"), "{}", window.log());
    pick(&mut window, &bar, "Redo");
    assert!(window.log().ends_with("|typed "), "{}", window.log());
}
