//! Simple's open chats side by side (`apps/simple/components/chat-sheets`),
//! with the pointer and the keyboard as a user has them.

use {
    super::{
        simple_drag::{drawn, open_simple_with},
        *,
    },
    gpui_kit::MouseButton,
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
		if type(msg) == "table" and msg.sheet and msg.phase == "up" then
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

/// A chat that waits for an answer, at the left of the current one and as
/// narrow as a layout makes it: it gets wider as it becomes the current one.
const ASKS: &str = r#"
local agent_chat = use "agent-chat"
local chat_sheets = use "chat-sheets"
local detail = "cargo test --workspace --all-features -- --skip remote --nocapture and then the same again in release"
local function talk(n, current)
	return agent_chat {
		id = `talk-{n}`, chat = `c{n}`, to = "parent", focus = n == current,
		view = { id = `c{n}`, status = "live", waiting = n == 1, view = {
			status = "idle", accepts = true, rows = {}, queue = {},
			settings = {}, activities = {}, commands = {},
			permissions = if n == 1 then { { id = 7, title = "`" .. detail .. "`", tool = detail, options = {
				{ id = "yes", name = "Allow this command for as long as this chat is open", kind = "allow_once", allows = true },
				{ id = "no", name = "Refuse this command and say what to do in its place", kind = "reject_once" },
			} } } else {},
		} },
	}
end
return mod {
	init = function() return { log = "", current = 2 } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.sheet and msg.phase == "up" then
			state.current = msg.sheet
			logged(state, `sheet:{msg.sheet}`)
		elseif type(msg) == "table" and msg.permission then
			logged(state, `answer:{msg.option}`)
		end
	end,
	view = function(state)
		local columns, talks = {}, {}
		for n = 1, 2 do
			talks[n] = talk(n, state.current)
			table.insert(columns, { chats = { n }, width = 260, current = n == state.current })
		end
		return shell(state, ui.column {
			ui.row { class = "sheets", width = 900, height = 500, chat_sheets {
				columns = columns, talks = talks, width = 900,
				sheets = { { n = 1, title = "One", icon = "map", waiting = true, current = state.current == 1 }, { n = 2, title = "Two", icon = "map", current = state.current == 2 } },
			} },
		})
	end,
}"#;

/// Its chat gets wider, and the button moves, only once the press ended: the
/// answer is given, once.
#[gpui_kit::test]
fn a_press_on_an_answer_in_another_chat_gives_that_answer(cx: &mut TestAppContext) {
    let mut window = open_simple_with(cx, ASKS);
    let none = Modifiers::none();
    let before = window.bounds("chat-waiting-answer");
    let at = before.center();
    window.cx.simulate_mouse_move(at, None, none);
    window.cx.simulate_mouse_down(at, MouseButton::Left, none);
    window.settle();
    assert_eq!(window.bounds("chat-waiting-answer"), before);
    window.cx.simulate_mouse_up(at, MouseButton::Left, none);
    window.settle();
    let log = window.log();
    assert!(log.contains("|sheet:1"), "{log}");
    assert_eq!(log.matches("|answer:no").count(), 1, "{log}");
    assert!(window.bounds("chat-waiting-answer").size.width > before.size.width);
}
