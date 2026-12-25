//! `ui.agent_map` in a window: what it asks for once it is drawn, what it
//! tells of its board, and a click on a bubble.

use super::*;

/// A shell that logs what the map tells. `give` hands it a board, `stale`
/// says there is more, and `hide` takes it off the window.
const SHELL: &str = r#"
local BOARD = [=[{"from":0,"at":7200000,"agents":[
	{"id":"one","title":"One","project":"A","app":"Pi","runs":[[60,-1]]}],"links":[]}]=]
return mod {
	init = function() return { log = "", stale = 1, shown = true } end,
	update = function(state, msg)
		if msg == "give" then state.data = BOARD
		elseif msg == "stale" then state.stale += 1
		elseif msg == "hide" then state.shown = not state.shown
		elseif msg.look then logged(state, "look " .. msg.look)
		elseif msg.now then logged(state, "now " .. msg.now.working_count)
		elseif msg.selected ~= nil then
			state.selected = msg.selected or nil
			logged(state, "selected " .. tostring(msg.selected))
		end
		return state
	end,
	view = function(state)
		return shell(state, ui.column { class = "slot", grow = true,
			if state.shown then ui.agent_map { id = "map", data = state.data, stale = state.stale, selected = state.selected } else ui.text "none" })
	end,
}"#;

fn say(window: &mut Window, msg: &str) {
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.deliver("shell", msg.into(), cx));
    window.settle();
}

#[gpui_kit::test]
fn it_asks_only_while_drawn_and_tells_what_it_shows(cx: &mut TestAppContext) {
    let mut views = Registry::default();
    crate::agent_map::register(&mut views);
    let mut window = open_with(cx, folder(SHELL), views);
    let app = window.app.clone();
    let problems = window
        .cx
        .read_entity(&app, |app, _| format!("{:?}", app.workspace.problems()));
    assert_eq!(problems, "[]");
    assert_eq!(window.log().matches("look 1").count(), 1);
    say(&mut window, "hide");
    say(&mut window, "stale");
    assert!(!window.log().contains("look 2"), "{}", window.log());
    say(&mut window, "hide");
    assert_eq!(window.log().matches("look 2").count(), 1);
    say(&mut window, "give");
    assert!(window.log().contains("now 1"), "{}", window.log());
    // The only session is in the middle of the map, over the timeline, with
    // its circle's name (26 pixels, at the most it zooms) above it.
    let mut middle = window.bounds("slot").center();
    middle.y -= px(96.0 / 2.0 - 26.0);
    window.click_at(middle);
    assert!(window.log().contains("selected one"), "{}", window.log());
}
