//! The Edit menu's items act on the field that has focus, as a pick from
//! the menu dispatches them.

use {
    super::*,
    gpui_kit::{ClipboardItem, base::input},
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

#[gpui_kit::test]
fn the_edit_menu_acts_on_the_focused_field(cx: &mut TestAppContext) {
    let mut window = open(cx, FIELD);
    window.click("focus");
    window
        .cx
        .write_to_clipboard(ClipboardItem::new_string("acme".to_owned()));
    window.cx.dispatch_action(input::Paste);
    window.settle();
    assert!(window.log().ends_with("|typed acme"), "{}", window.log());
    window.cx.dispatch_action(input::SelectAll);
    window.cx.dispatch_action(input::Cut);
    window.settle();
    assert!(window.log().ends_with("|typed "), "{}", window.log());
    let copied = window.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("acme"));
    window.cx.dispatch_action(input::Undo);
    window.settle();
    assert!(window.log().ends_with("|typed acme"), "{}", window.log());
}
