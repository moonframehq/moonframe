//! Simple's open chats side by side (`apps/simple/components/chat-sheets`),
//! with the pointer and the keyboard as a user has them.

use super::{
    simple_drag::{drawn, open_simple_with},
    *,
};

const SHELL: &str = r#"
local agent_chat = use "agent-chat"
local chat_sheets = use "chat-sheets"
local function talk(n, current)
	return agent_chat {
		id = `talk-{n}`, chat = `c{n}`, to = "parent", focus = n == current,
		view = { id = `c{n}`, status = "live", view = {
			status = "idle", accepts = true, rows = {}, permissions = {}, queue = {},
			settings = {}, activities = {}, commands = {},
		} },
	}
end
return mod {
	init = function() return { log = "", current = 1 } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.sheet and msg.phase ~= "up" then
			state.current = msg.sheet
			logged(state, `sheet:{msg.sheet}`)
		end
	end,
	view = function(state)
		local columns, talks = {}, {}
		for n = 1, 2 do
			talks[n] = talk(n, state.current)
			table.insert(columns, { chats = { n }, width = 300, current = n == state.current })
		end
		return shell(state, ui.column {
			ui.row { class = "sheets", width = 600, height = 400, chat_sheets {
				columns = columns, talks = talks, width = 600,
				sheets = { { n = 1, title = "One", icon = "map", current = state.current == 1 }, { n = 2, title = "Two", icon = "map", current = state.current == 2 } },
			} },
		})
	end,
}"#;

const ONE: &str = "shell/agent-chat#talk-1";
const TWO: &str = "shell/agent-chat#talk-2";

/// The message box of the chat at the left or the right.
fn message_box(window: &mut Window<'_>, right: bool) -> Point<Pixels> {
    let sheets = window.bounds("sheets");
    let y = window.bounds("agent-chat-composer").top() + px(14.);
    point(
        sheets.left()
            + px(if right {
                450.
            } else {
                150.
            }),
        y,
    )
}

/// One click makes the other chat current and puts the keyboard in its box,
/// and what was typed in the first stays there.
#[gpui_kit::test]
fn a_click_in_another_chat_s_box_types_there(cx: &mut TestAppContext) {
    let mut window = open_simple_with(cx, SHELL);
    let at = message_box(&mut window, false);
    window.click_at(at);
    window.typed("for one");
    let at = message_box(&mut window, true);
    window.click_at(at);
    assert_eq!(window.log(), "|sheet:2");
    window.typed("for two");
    let holds = |window: &mut Window<'_>, key, text: &str| drawn(window, key).contains(text);
    assert!(holds(&mut window, ONE, "for one") && holds(&mut window, TWO, "for two"));
    assert!(!holds(&mut window, ONE, "for two"));
}
