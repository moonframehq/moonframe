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

/// The Copy button under a message copies its text as written, shows a check,
/// and is a Copy button again once the user clicks elsewhere.
#[gpui_kit::test]
fn a_message_is_copied_as_written(cx: &mut TestAppContext) {
    const PROMPT: &str = "  Why?\n\tline two";
    const ANSWER: &str = "**Because** of `this`";
    let chat = |kind: &str, text: &str| {
        CHAT.replace(
            "rows = {}",
            &format!("rows = {{ {{ type = {kind:?}, key = \"m1\", text = {text:?} }} }}"),
        )
    };
    let copied = |window: &mut Window<'_>| {
        window.cx.read_entity(&window.app, |app, _| {
            let rows = app.workspace.list("shell/agent-chat#test", "transcript");
            format!("{:?}", rows.expect("the transcript").rows).contains("\"Copied\"")
        })
    };
    // The marks only a chat draws go from an answer, not from a prompt.
    for (kind, text, expected) in [
        ("user", PROMPT, PROMPT),
        ("answer", ANSWER, ANSWER),
        ("user", ":green[**pass**]", ":green[**pass**]"),
        ("answer", ":green[**pass**]", "**pass**"),
    ] {
        let mut window = open(cx, &chat(kind, text));
        assert!(!copied(&mut window), "{kind}");
        window.click("chat-copy-bar");
        let held = window.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(held.as_deref(), Some(expected), "{kind}");
        assert!(copied(&mut window), "{kind}");
        window.click("agent-chat-composer");
        assert!(!copied(&mut window), "{kind}");
    }
    let streaming =
        chat("answer", ANSWER).replace("key = \"m1\"", "key = \"m1\", streaming = true");
    let mut window = open(cx, &streaming);
    assert!(window.shows("chat-copy"));
    assert!(!window.shows("chat-copy-bar"));
}

/// `chat-copy` sends what it does to the mod in `to`, and draws the message
/// before anything was copied, when it has nothing of its own to send there.
#[gpui_kit::test]
fn a_copied_message_tells_the_mod_named_in_to(cx: &mut TestAppContext) {
    const COPY: &str = r#"
local chat_copy = use "chat-copy"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		state.copied = if msg.on then msg.copied else nil
		logged(state, `{msg.copied}:{msg.on}`)
	end,
	view = function(state)
		return shell(state, ui.column {
			chat_copy { key = "m1", text = "Hello", to = "shell", copied = state.copied == "m1",
				ui.row { class = "words", ui.text "Hello" } },
			ui.row { class = "elsewhere", height = 40, ui.text "Elsewhere" },
		})
	end,
}"#;
    let mut window = open(cx, COPY);
    assert!(window.shows("words"));
    window.click("chat-copy-bar");
    assert_eq!(window.log(), "|m1:true");
    window.click("elsewhere");
    assert_eq!(window.log(), "|m1:true|m1:false");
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
    let mut window = open_with_natives(
        cx,
        dir,
        Registry::default(),
        crate::natives::natives(&crate::app::Windows::default()),
    );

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
