//! A chat's sub-agents in Simple (`apps/simple/components`): the pill over the
//! message box, and the panel it opens.

use super::{
    simple_drag::{drawn, open_simple_with},
    *,
};

const SHELL: &str = r#"
local pill = use "subagents-pill"
local panel = use "subagents-panel"
local side_panel = use "side-panel"
local agents = {}
for index = 1, 24 do
	local turn = (index - 1) // 6
	table.insert(agents, {
		call_id = `c{index}`, label = `Look into {index}`, took = "12s", ended_ms = if index == 5 then 9 else nil,
		status = if index == 24 then "running" elseif index == 3 then "failed" else "done",
		turn = `e{turn}`, prompt = if index % 6 == 1 then `Question {turn}` else nil,
	})
end
return mod {
	init = function() return { log = "", agents = { n = 0 } } end,
	update = function(state, msg)
		if type(msg) ~= "table" then return end
		if msg.subagents then
			state.agents = { n = state.agents.n + 1, pick = msg.pick }
		elseif msg.open_subagent then
			logged(state, "open:" .. msg.open_subagent)
		elseif msg.close_subagent then
			logged(state, "close:" .. msg.close_subagent)
		end
	end,
	view = function(state)
		return shell(state, ui.row {
			ui.column { width = 400, height = 560, ui.spacer(), pill { id = "pill", chat = "c", agents = agents, to = "parent" } },
			ui.column { width = 320, height = 560, panel { id = "all", chat = "c", wanted = state.agents, to = "shell",
				view = { subagents = agents, opened = { { call_id = "c23", earlier = 0, steps = {}, result = "Found it" } } } } },
			ui.column { width = 320, height = 560, side_panel { id = "side", width = 320, plugins = { "notes" }, chat = "c", agents = state.agents } },
		})
	end,
}"#;

#[gpui_kit::test]
fn the_pill_lists_the_recent_ones_and_opens_any_in_the_panel(cx: &mut TestAppContext) {
    let mut window = open_simple_with(cx, SHELL);
    const PILL: &str = "shell/subagents-pill#pill";
    const PANEL: &str = "shell/subagents-panel#all";
    const SIDE: &str = "shell/side-panel#side";
    assert!(drawn(&mut window, PILL).contains("24 sub-agents · 1 running"));
    window.click("subagents-pill");
    // One running, and the last three to end: the fifth took longest.
    let list = drawn(&mut window, PILL);
    for (label, listed) in [(24, true), (23, true), (22, true), (21, false), (5, true)] {
        let name = format!("\"Look into {label}\"");
        assert_eq!(list.contains(&name), listed, "{label}");
    }
    assert!(list.contains("See all 24"));

    // The panel has them all, the newest prompt first.
    let all = drawn(&mut window, PANEL);
    assert!(all.contains("\"Look into 1\"") && all.contains("\"Look into 24\""));
    assert!(all.find("Question 3").unwrap() < all.find("Question 0").unwrap());
    assert!(!drawn(&mut window, SIDE).contains("subagents-panel"));

    // The last one listed is right over "See all": it opens there, and in its
    // tab.
    let all = window.bounds("subagents-all");
    window.click_at(point(all.center().x, all.top() - px(16.)));
    assert!(window.log().contains("open:c22"), "{}", window.log());
    assert!(drawn(&mut window, SIDE).contains("subagents-panel"));
    assert!(!drawn(&mut window, PILL).contains("See all 24"), "closed");

    // Asked for all of them, none is open any more.
    window.click("subagents-pill");
    window.click("subagents-all");
    assert!(window.log().contains("close:c22"), "{}", window.log());
}
