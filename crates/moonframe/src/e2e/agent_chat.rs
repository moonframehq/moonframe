//! `agent-chat` from the keyboard: Enter completes a `/` command (the
//! commands are only in `build`'s view, never in `update`), then sends.

use super::*;

const CHAT: &str = r#"
local agent_chat = use "agent-chat"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.prompt then
			logged(state, "prompt:" .. msg.prompt)
		elseif type(msg) == "table" and msg.setting then
			logged(state, "setting:" .. msg.setting .. "=" .. tostring(msg.value))
		end
	end,
	view = function(state)
		return shell(state, agent_chat {
			id = "test", chat = "c", to = "parent",
			view = { id = "c", status = "live", view = {
				status = "idle", accepts = true, rows = {}, permissions = {}, queue = {},
				settings = {}, activities = {},
				commands = { { name = "review", description = "Review" }, { name = "reset", description = "Reset" } },
			} },
		})
	end,
}"#;

#[gpui_kit::test]
fn enter_completes_a_slash_command_then_sends_it(cx: &mut TestAppContext) {
    let mut window = open(cx, CHAT);
    window.typed("/re");
    window.keys("down");
    window.keys("enter");
    assert_eq!(window.log(), "", "completing sends nothing");
    window.typed("now");
    window.keys("enter");
    assert_eq!(window.log(), "|prompt:/reset now");
}

/// Drive the recording example through GPUI's keyboard dispatch and the native provider.
#[cfg(feature = "chat-recording")]
#[gpui_kit::test]
#[ignore = "needs sheprd-acp built with integration-test on PATH"]
fn scripted_chat_records_stops_and_replays(cx: &mut TestAppContext) {
    // The native provider delivers events from its socket and worker threads.
    cx.executor().allow_parking();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/screencast/chat");
    let dir = folder(&std::fs::read_to_string(example.join("main.luau")).unwrap());
    let provider = dir.path().join("providers/chat");
    std::fs::create_dir_all(&provider).unwrap();
    let config = example.join("providers/chat");
    let manifest = std::fs::read_to_string(config.join("provider.toml")).unwrap();
    // Require a deliberate choice. A broken picker cannot send to a live model.
    std::fs::write(
        provider.join("provider.toml"),
        manifest.replace("\"Mockup\"", "\"unselected\""),
    )
    .unwrap();
    std::fs::copy(config.join("chat.json"), provider.join("chat.json")).unwrap();
    let mut window = open_with_natives(cx, dir, Registry::default(), crate::natives::natives());

    let until = |window: &mut Window<'_>, description: &str, matches: fn(&str) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            // Fires the timer a delivery past its budget resumes on.
            window
                .cx
                .executor()
                .advance_clock(std::time::Duration::from_millis(2));
            window.settle();
            let view = window.cx.read_entity(&window.app, |app, _| {
                format!(
                    "{:?}",
                    app.workspace
                        .slot("shell/agent-chat#recording")
                        .and_then(|s| s.view())
                        .map(|view| view.snapshot().tree)
                )
            });
            if matches(&view) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{description}: {view}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };

    until(&mut window, "agent picker", |v| v.contains("unselected"));
    window.click("dropdown-trigger");
    let menu = window.bounds("menu");
    // The local fixture follows the installed agents.
    window.click_at(point(menu.center().x, menu.bottom() - px(14.)));
    until(&mut window, "selected Mockup", |v| {
        v.contains("Mockup") && !v.contains("unselected")
    });
    let composer = window.bounds("agent-chat-composer");
    window.click_at(point(composer.center().x, composer.top() + px(14.)));
    let prompt = "What changed in the sidebar?";
    window.typed(prompt);
    window.keys("enter");
    until(&mut window, "partial Markdown and Stop", |v| {
        v.contains("cursor:)") && v.contains("\"Stop\"")
    });
    window.keys("escape");
    until(&mut window, "cancelled and idle", |v| {
        v.contains("Stopped after") && !v.contains("\"Stop\"")
    });
    window.typed(prompt);
    window.keys("enter");
    until(&mut window, "complete Markdown and idle", |v| {
        v.contains("even when two branches share a name.")
            && !v.contains("cursor:)")
            && !v.contains("\"Stop\"")
    });
    window.typed("Show me an example.");
    window.keys("enter");
    until(&mut window, "follow-up with inline code", |v| {
        v.contains("**orchard**") && v.contains("`fix/login`") && !v.contains("\"Stop\"")
    });
}
