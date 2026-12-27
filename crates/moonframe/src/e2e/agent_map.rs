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
