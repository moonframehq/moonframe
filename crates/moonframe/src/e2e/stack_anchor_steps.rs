//! A scrolling column keeps what is being read in place even when the row
//! it kept goes: a chat that drops the steps between its messages (and
//! brings them back) leaves the message being read where it is.

use super::*;

/// Ten turns, each a message then three steps; `steps` hides or shows the
/// steps, as a chat's Chat/Agent switch does.
const CHAT: &str = r##"
return mod {
	init = function() return { log = "", steps = true } end,
	update = function(state, msg)
		if msg == "steps" then state.steps = not state.steps end
	end,
	view = function(state)
		local rows = {}
		for turn = 1, 10 do
			table.insert(rows, ui.row { key = `message-{turn}`, height = 60,
				class = if turn == 6 then "target" else nil, ui.text { `message {turn}` } })
			if state.steps then
				for step = 1, 3 do
					table.insert(rows, ui.row { key = `step-{turn}-{step}`, height = 30,
						ui.text { `step {turn}.{step}` } })
				end
			end
		end
		return shell(state, ui.column {
			ui.row { class = "steps", msg = "steps", ui.text "Steps" },
			ui.column { class = "chat", height = 300, gap = "none", scroll = true, table.unpack(rows) },
		})
	end,
}
"##;

#[gpui_kit::test]
fn dropping_the_rows_above_and_the_kept_one_leaves_the_message_in_place(cx: &mut TestAppContext) {
    let mut window = open(cx, CHAT);
    let chat = window.bounds("chat");
    // Scrolled so message 6 is 40 below the top: the steps of turn 5 show
    // above it, the first of them cut by the top.
    let laid = window.bounds("target");
    window.wheel("chat", f32::from(laid.top() - chat.top()) - 40.);
    let before = window.bounds("target");
    assert!(
        (f32::from(before.top() - chat.top()) - 40.).abs() < 1.,
        "message 6 shows below steps: {before:?} in {chat:?}"
    );
    window.click("steps");
    let after = window.bounds("target");
    assert!(
        (f32::from(after.top()) - f32::from(before.top())).abs() < 1.,
        "the steps went, the message stayed: {before:?} {after:?}"
    );
    // And back: the steps return above it, and it stays.
    window.click("steps");
    let again = window.bounds("target");
    assert!(
        (f32::from(again.top()) - f32::from(before.top())).abs() < 1.,
        "the steps came back, the message stayed: {before:?} {again:?}"
    );
}
