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

/// A shell that gives the list a day of three messages, and logs what it says.
const TALK: &str = r#"
local DAY = [=[{"from":0,"at":7200000,
	"agents":[{"id":"a","app":"claude","name":"Mail search","parent":null,"folder":null,"since":null}],
	"messages":[
		{"id":"1","at":600000,"from":"user","to":{"agent":"a"},"kind":"prompt","words":{"said":{"text":"Why is it slow?","cut":false}}},
		{"id":"2","at":660000,"from":{"agent":"a"},"to":{"agent":"a"},"kind":"woken","words":"silent"},
		{"id":"3","at":720000,"from":{"agent":"a"},"to":"user","kind":"reply","words":{"said":{"text":"Fixed.","cut":false}}}]}]=]
return mod {
	init = function() return { log = "", stale = 1, hidden = {} } end,
	update = function(state, msg)
		if msg == "give" then state.talk = DAY
		elseif msg.look then logged(state, "look " .. msg.look)
		elseif msg.hidden then
			state.hidden = msg.hidden
			logged(state, "hidden " .. table.concat(msg.hidden, "+") .. ".")
		end
		return state
	end,
	view = function(state)
		return shell(state, ui.column { class = "slot", grow = true,
			ui.agent_map { id = "talk", show = "list", talk = state.talk, hidden = state.hidden, stale = state.stale } })
	end,
}"#;

#[gpui_kit::test]
fn the_list_shows_each_message_until_its_kind_is_hidden(cx: &mut TestAppContext) {
    let mut views = Registry::default();
    crate::agent_map::register(&mut views);
    let mut window = open_with(cx, folder(TALK), views);
    assert_eq!(window.log().matches("look 1").count(), 1);
    assert!(!window.shows("agent-talk-row-0"));
    say(&mut window, "give");
    for row in ["agent-talk-row-0", "agent-talk-row-1", "agent-talk-row-2"] {
        assert!(window.shows(row), "no {row}");
    }
    // The newest is on top.
    let top = |window: &mut Window, row| window.bounds(row).top();
    assert!(top(&mut window, "agent-talk-row-2") < top(&mut window, "agent-talk-row-0"));
    let own = window.bounds("agent-talk-Wake-ups").center();
    window.click_at(own);
    assert!(window.log().contains("hidden own."), "{}", window.log());
    assert!(!window.shows("agent-talk-row-2"));
    // The start of the timeline is before the first message.
    let track = window.bounds("agent-talk-track");
    window.click_at(point(track.left() + px(2.0), track.center().y));
    assert!(!window.shows("agent-talk-row-0"));
}

/// Sixty messages to scroll through, and one more once told so.
const MORE: &str = r#"
local function day(count)
	local said = {}
	for at = 1, count do
		table.insert(said, `\{"id":"{at}","at":{at * 60000},"from":"user","to":\{"agent":"a"},"kind":"prompt","words":"silent"}`)
	end
	return `\{"from":0,"at":7200000,"agents":[],"messages":[{table.concat(said, ",")}]}`
end
return mod {
	init = function() return { log = "", count = 60 } end,
	update = function(state, msg)
		if msg == "more" then state.count += 1 end
		return state
	end,
	view = function(state)
		return shell(state, ui.column { class = "slot", grow = true,
			ui.agent_map { id = "talk", show = "list", talk = day(state.count) } })
	end,
}"#;

#[gpui_kit::test]
fn a_new_message_does_not_move_what_is_read(cx: &mut TestAppContext) {
    let mut views = Registry::default();
    crate::agent_map::register(&mut views);
    let mut window = open_with(cx, folder(MORE), views);
    window.settle();
    let row = "agent-talk-row-40";
    let over = window.bounds("agent-talk-row-58").center();
    window.cx.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-500.0))),
        ..Default::default()
    });
    window.settle();
    let before = window.bounds(row).top();
    say(&mut window, "more");
    assert_eq!(window.bounds(row).top(), before);
}

#[gpui_kit::test]
fn played_the_day_comes_back_message_by_message(cx: &mut TestAppContext) {
    let mut views = Registry::default();
    crate::agent_map::register(&mut views);
    let mut window = open_with(cx, folder(TALK), views);
    say(&mut window, "give");
    window.click("agent-talk-play");
    assert!(!window.shows("agent-talk-row-0"), "it begins at the start");
    let mut seen = Vec::new();
    // It plays by the clock on the wall: under four seconds for three messages.
    let started = std::time::Instant::now();
    while seen.len() < 3 && started.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(40));
        window
            .cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(300));
        window.settle();
        for row in ["agent-talk-row-0", "agent-talk-row-1", "agent-talk-row-2"] {
            if !seen.contains(&row) && window.shows(row) {
                seen.push(row);
            }
        }
    }
    let order = ["agent-talk-row-0", "agent-talk-row-1", "agent-talk-row-2"];
    assert_eq!(seen, order);
}

#[gpui_kit::test]
fn a_message_picked_is_there_in_full(cx: &mut TestAppContext) {
    let mut views = Registry::default();
    crate::agent_map::register(&mut views);
    let long = TALK.replace("Why is it slow?", &"Why is it slow? ".repeat(18));
    let mut window = open_with(cx, folder(&long), views);
    say(&mut window, "give");
    assert!(!window.shows("agent-talk-words"));
    window.click("agent-talk-row-0");
    let tall = window.bounds("agent-talk-words").size.height;
    assert!(tall > px(56.0) && tall <= px(200.0), "{tall}");
}

/// A shell that searches the board for what it is told.
const SEARCH: &str = r#"
local BOARD = [=[{"from":0,"at":7200000,"agents":[
	{"id":"one","title":"Draw the profile","project":"A","runs":[[60,-1]]},
	{"id":"two","title":"Try another way","project":"A","runs":[[90,400]]}],"links":[]}]=]
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if type(msg) == "string" then state.words = msg
		elseif msg.now then
			local found = msg.now.found
			logged(state, if found then `found {found.titled_count} {found.said_count}` else "no search")
		end
		return state
	end,
	view = function(state)
		return shell(state, ui.column { class = "slot", grow = true,
			ui.agent_map { id = "map", data = BOARD, find = if state.words then { words = state.words, said = { "two" } } else nil } })
	end,
}"#;

#[gpui_kit::test]
fn it_tells_what_a_search_finds(cx: &mut TestAppContext) {
    let mut views = Registry::default();
    crate::agent_map::register(&mut views);
    let mut window = open_with(cx, folder(SEARCH), views);
    assert!(window.log().contains("no search"), "{}", window.log());
    say(&mut window, "PROFILE");
    assert!(window.log().contains("found 1 1"), "{}", window.log());
    say(&mut window, "another");
    assert!(window.log().contains("found 1 0"), "{}", window.log());
}

/// A shell that asks for a video at `path`, and stops it when told.
#[cfg(target_os = "macos")]
fn filming(path: &str) -> String {
    format!(
        r#"
local BOARD = [=[{{"from":0,"at":7200000,"agents":[
	{{"id":"one","title":"One","project":"A","app":"Pi","runs":[[60,-1]]}}],"links":[]}}]=]
return mod {{
	init = function() return {{ log = "", seq = 0 }} end,
	update = function(state, msg)
		if msg == "film" then state.seq += 1
		elseif msg.film and msg.film.path then logged(state, "saved " .. msg.film.seq)
		elseif msg.film and msg.film.error then logged(state, "refused " .. msg.film.seq)
		end
		return state
	end,
	view = function(state)
		return shell(state, ui.column {{ class = "slot", grow = true,
			ui.agent_map {{ id = "map", data = BOARD, speed = 50, film = if state.seq > 0 then {{ seq = state.seq, to = "{path}" }} else nil }} }})
	end,
}}"#
    )
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn a_video_goes_only_where_the_user_said(cx: &mut TestAppContext) {
    let out = tempfile::tempdir().unwrap();
    let path = out.path().join("Agents.mp4");
    let mut views = Registry::default();
    crate::agent_map::register(&mut views);
    let mut window = open_with(cx, folder(&filming(path.to_str().unwrap())), views);
    say(&mut window, "film");
    assert!(window.log().contains("refused 1"), "{}", window.log());
    assert!(!path.exists());
    moonframe_providers::grant_save("shell", &path);
    window.cx.executor().allow_parking();
    say(&mut window, "film");
    let since = std::time::Instant::now();
    while !window.log().contains("saved 2") {
        assert!(since.elapsed().as_secs() < 60, "{}", window.log());
        std::thread::sleep(std::time::Duration::from_millis(50));
        window.settle();
    }
    assert!(path.metadata().unwrap().len() > 10_000);
}

/// Two publishers, one of whose streams is followed.
const FLOW: &str = r#"
local EVENTS = [=[{"from":0,"at":7200,
	"streams":[{"name":"sky/reading","by":"sky"},{"name":"cups/cup","by":"cups"}],
	"follows":[{"stream":0,"name":"log","start":0,"seen":2}],
	"events":[[0,1,600],[0,2,1200],[1,1,1800]]}]=]
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg == "give" then state.flow = EVENTS end
		return state
	end,
	view = function(state)
		return shell(state, ui.column { class = "slot", grow = true,
			ui.agent_map { id = "flow", show = "flow", flow = state.flow } })
	end,
}"#;

#[gpui_kit::test]
fn the_flow_puts_publishers_before_streams_before_followers(cx: &mut TestAppContext) {
    let mut views = Registry::default();
    crate::agent_map::register(&mut views);
    let mut window = open_with(cx, folder(FLOW), views);
    // Not the list's filters while there is nothing to show.
    assert!(!window.shows("agent-flow") && !window.shows("agent-talk"));
    say(&mut window, "give");
    assert!(window.shows("agent-flow"));
    assert!(!window.shows("agent-talk-Wake-ups"));
    let left = |window: &mut Window, node: usize| {
        let node: &'static str = [
            "agent-flow-node-0",
            "agent-flow-node-1",
            "agent-flow-node-4",
        ][node];
        window.bounds(node).left()
    };
    let places = [0, 1, 2].map(|node| left(&mut window, node));
    assert!(places[0] < places[1] && places[1] < places[2], "{places:?}");
    // A pick, the start of the time and a replay all draw.
    let node = window.bounds("agent-flow-node-0").center();
    window.click_at(node);
    let track = window.bounds("agent-talk-track");
    window.click_at(point(track.left() + px(2.0), track.center().y));
    let play = window.bounds("agent-talk-play").center();
    window.click_at(play);
    assert!(window.shows("agent-flow-node-4"));
}
