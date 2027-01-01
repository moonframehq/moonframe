//! Cases that cross component, parser and window lifetimes.

use super::*;

/// The default inspect shortcut, `secondary-shift-x`, as this platform binds it.
const INSPECT: &str = if cfg!(target_os = "macos") {
    "cmd-shift-x"
} else {
    "ctrl-shift-x"
};

/// A window whose shell mounts the real `mods/feedback`, with the window
/// it opens.
fn with_feedback(cx: &mut TestAppContext) -> Window<'_> {
    let dir = folder(
        r#"
return mod {
    init = function() return { log = "" } end,
    view = function(state)
        return shell(state, ui.column { grow = true,
            ui.row { class = "target", ui.text "Pick me" }, ui.mount "feedback" })
    end,
}"#,
    );
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    std::fs::create_dir(dir.path().join("mods")).unwrap();
    for name in ["feedback", "feedback-window"] {
        std::os::unix::fs::symlink(
            app.join("mods").join(name),
            dir.path().join("mods").join(name),
        )
        .unwrap();
    }
    open_in(cx, dir)
}

impl Window<'_> {
    /// What the feedback window's mod draws, as a string to search: it
    /// opens in a window of its own, which this test window does not draw.
    fn feedback_window(&mut self) -> String {
        let app = self.app.clone();
        self.cx.read_entity(&app, |app, _| {
            format!(
                "{:?}",
                app.workspace
                    .slot("feedback-window")
                    .and_then(|slot| slot.view())
            )
        })
    }

    /// Whether the feedback mod has its window open.
    fn feedback_open(&mut self) -> bool {
        let app = self.app.clone();
        self.cx.read_entity(&app, |app, _| {
            let state = app.workspace.slot("feedback").and_then(|slot| slot.state());
            matches!(state, Some(Ok(moonframe_core::Data::Map(fields))) if fields.get("open") == Some(&moonframe_core::Data::Bool(true)))
        })
    }
}

#[gpui_kit::test]
fn the_inspect_shortcut_opens_the_window_on_a_pick(cx: &mut TestAppContext) {
    let mut window = with_feedback(cx);
    assert!(!window.feedback_window().contains("feedback-chip"));
    window.keys(INSPECT);
    window.click("target");
    assert!(
        !window.feedback_window().contains("feedback-chip"),
        "the card chooses the level first"
    );
    window.keys("enter");
    assert!(window.feedback_open(), "using the pick opens the window");
    let drawn = window.feedback_window();
    assert!(drawn.contains("feedback-chip"), "with the pick attached");
    assert!(
        drawn.contains("Selected in Moonframe"),
        "and its report, for the Copy button"
    );
    assert!(
        !window.shows("feedback-body"),
        "in a window of its own, not over the app"
    );
}

#[gpui_kit::test]
fn the_inspect_shortcut_follows_the_settings_live(cx: &mut TestAppContext) {
    let mut window = with_feedback(cx);
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.set_inspect_shortcut(Some("cmd-alt-p"), cx)
    });
    window.keys(INSPECT);
    assert!(
        !app.read_with(window.cx, |app, _| app.inspector.picking),
        "the old key"
    );
    window.keys("cmd-alt-p");
    assert!(
        app.read_with(window.cx, |app, _| app.inspector.picking),
        "the new key"
    );
    window.keys("escape");
    app.update(window.cx, |app, cx| app.set_inspect_shortcut(Some(""), cx));
    window.keys("cmd-alt-p");
    assert!(
        !app.read_with(window.cx, |app, _| app.inspector.picking),
        "turned off"
    );
}

#[gpui_kit::test]
fn escaping_the_inspect_shortcut_leaves_the_window_closed(cx: &mut TestAppContext) {
    let mut window = with_feedback(cx);
    window.keys(INSPECT);
    window.keys("escape");
    assert!(!window.feedback_open(), "nothing was picked");
}

#[gpui_kit::test]
fn a_pick_for_a_mod_waits_on_its_card(cx: &mut TestAppContext) {
    let mut window = with_feedback(cx);
    let app = window.app.clone();
    window.keys(INSPECT);
    window.click("target");
    assert!(
        app.read_with(window.cx, |app, _| app.inspector.selected.is_some()),
        "the card shows the pick"
    );
    window.keys("escape");
    assert!(!window.feedback_open(), "cancelled: nothing attached");
    assert!(
        app.read_with(window.cx, |app, _| app.inspector.asker.is_none()),
        "the mod heard there was no pick"
    );
}

#[gpui_kit::test]
fn a_finished_recorder_releases_the_keyboard(cx: &mut TestAppContext) {
    let mut window = open(cx, RECORDER);
    window.click("shortcut-field");
    window.keys("cmd-shift-p");
    window.keys("cmd-k");
    assert_eq!(window.log().matches("keys=").count(), 1, "{}", window.log());
    window.click("shortcut-field");
    window.keys("escape");
    window.keys("cmd-j");
    assert_eq!(window.log().matches("keys=").count(), 1, "{}", window.log());
}

#[gpui_kit::test]
fn a_document_can_open_at_a_requested_heading(cx: &mut TestAppContext) {
    let main = format!(
        r###"{LONG}
return mod {{
    init = function() return {{ log = "" }} end,
    update = function(state, msg) logged(state, "section=" .. msg.heading) end,
    view = function(state)
        return shell(state, ui.markdown {{ text = LONG, grow = true, scroll = true,
            section = "reading", reveal = {{ at = string.find(LONG, "## Section 20", 1, true) - 1 }},
        }})
    end,
}}"###
    );
    let mut window = open(cx, &main);
    assert_eq!(section(&window.log()), 20, "{}", window.log());
}

#[cfg(feature = "math")]
#[gpui_kit::test]
fn inline_math_is_recognized_in_an_appended_paragraph(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
return mod {
    init = function() return { log = "", text = "A sufficiently long introduction.\n\n$x" } end,
    update = function(state, msg)
        if msg == "finish" then state.text ..= "$"
        else logged(state, "count=" .. msg.count) end
    end,
    view = function(state)
        return shell(state, ui.column { grow = true,
            ui.row { class = "finish", msg = "finish", ui.text "Finish" },
            ui.markdown { text = state.text, grow = true, find = "$x$", found = "found", stream = true },
        })
    end,
}"#,
    );
    window.click("finish");
    assert!(window.log().contains("count=0"), "{}", window.log());
    assert!(!window.log().contains("count=1"), "{}", window.log());
}

fn chat_source(text: &str) -> String {
    let main = format!(
        r#"local markdown = use "chat-markdown"
return mod {{ view = function() return markdown {{ text = {}, cursor = true }} end }}"#,
        serde_json::to_string(text).unwrap(),
    );
    let dir = folder(&main);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("shell").unwrap();
    assert!(slot.error().is_none(), "{:?}", slot.error());
    let Some(moonframe_core::Node::Markdown(doc)) = slot.view() else {
        panic!("expected chat markdown: {:?}", slot.view());
    };
    doc.text.clone()
}

#[test]
fn the_streaming_cursor_stays_outside_completed_code_fences() {
    for fence in ["```", "~~~~"] {
        for ending in ["", "\n"] {
            let source = chat_source(&format!("{fence}lua\nprint(1)\n{fence}{ending}"));
            let markdown::mdast::Node::Root(root) =
                markdown::to_mdast(&source, &markdown::ParseOptions::gfm()).unwrap()
            else {
                panic!("no document");
            };
            let markdown::mdast::Node::Code(code) = &root.children[0] else {
                panic!("no code block");
            };
            assert_eq!(code.value, "print(1)", "{source}");
            assert!(
                matches!(
                    root.children.last(),
                    Some(markdown::mdast::Node::Paragraph(_))
                ),
                "{source}"
            );
        }
    }
}

#[test]
fn streaming_emphasis_preserves_closed_marks_and_identifiers() {
    for text in [
        "_hello_ world",
        "_hello_",
        "snake_case",
        "__hello__",
        "**hello**",
    ] {
        assert_eq!(chat_source(text), format!("{text} [](cursor:)"));
    }
    assert_eq!(chat_source("_hello"), "_hello_ [](cursor:)");
    assert_eq!(
        chat_source("**hello\nworld"),
        "**hello\nworld** [](cursor:)"
    );
}

#[test]
fn the_marks_of_an_agent_in_a_chat_read_as_markdown() {
    for (text, drawn) in [
        // Each word wraps by itself; the space between them grows too.
        (
            "Moonframe has :big[260 components], by file.",
            r#"Moonframe has ![260](size:big+ "size") ![components](size:big "size"), by file."#,
        ),
        (
            "Tests :huge[**pass**]",
            r#"Tests ![pass](size:huge "size")"#,
        ),
        // In color, bold where it was, alone or with a size.
        (
            "Tests :green[**all** pass], :red[2 fail]",
            r#"Tests ![all](size:green.bold+ "size") ![pass](size:green "size"), ![2](size:red+ "size") ![fail](size:red "size")"#,
        ),
        (
            ":green[**two words**] :big[:red[no]] :red[:big[no]]",
            r#"![two](size:green.bold+ "size") ![words](size:green.bold "size") ![no](size:big.red "size") ![no](size:big.red "size")"#,
        ),
        ("| :orange[$12] |", r#"| ![\$12](size:orange "size") |"#),
        (":blue[`just ci`]", "`just ci`"),
        // Bold across lines and nested marks, and none left over after.
        (
            ":green[**one\ntwo\nthree**] :red[no]",
            "![one](size:green.bold \"size\")\n![two](size:green.bold \"size\")\n![three](size:green.bold \"size\") ![no](size:red \"size\")",
        ),
        (
            ":green[**one :big[two] three**]",
            r#"![one](size:green.bold "size") ![two](size:big.green.bold "size") ![three](size:green.bold "size")"#,
        ),
        // Still being written, or running on to the next line.
        ("About :big[26", r#"About ![26](size:big "size")"#),
        (
            "Now :big[one\ntwo] three",
            "Now ![one](size:big \"size\")\n![two](size:big \"size\") three",
        ),
        (
            "See :big[[the docs](https://a.b)]",
            "See [the docs](https://a.b)",
        ),
        (
            "::button[Open](https://a.b/c){expires=1h}",
            "[Open](https://a.b/c)",
        ),
        ("Done.\n::confetti", "Done."),
        ("Done.\n\n:::slam\nIt works.\n:::", "Done.\n\n\nIt works."),
        (":::modal Look here\nNow.\n:::", "\n**Look here**\n\nNow."),
    ] {
        assert_eq!(chat_source(text), format!("{drawn} [](cursor:)"), "{text}");
    }
}

/// What a picture of each word in `source` says once parsed, as drawn.
fn pictured(source: &str) -> Vec<String> {
    fn gather(node: &markdown::mdast::Node, into: &mut Vec<String>) {
        if let markdown::mdast::Node::Image(image) = node {
            into.push(image.alt.clone());
        }
        for child in node.children().into_iter().flatten() {
            gather(child, into);
        }
    }
    let mut words = Vec::new();
    let root = markdown::to_mdast(source, &markdown::ParseOptions::gfm()).unwrap();
    gather(&root, &mut words);
    words
}

#[test]
fn a_colored_word_keeps_every_character_that_is_no_mark() {
    for (text, words) in [
        ("__init__", vec!["__init__"]),
        ("_private", vec!["_private"]),
        ("MAX_SIZE_", vec!["MAX_SIZE_"]),
        ("*.rs and *.toml", vec!["*.rs", "and", "*.toml"]),
        ("**kwargs", vec!["**kwargs"]),
        ("2 * 3", vec!["2", "*", "3"]),
        ("2**8", vec!["2**8"]),
        ("Vec<T>", vec!["Vec<T>"]),
        ("$12-$15", vec!["$12-$15"]),
        (r"a\]b \*c\*", vec!["a]b", "*c*"]),
        (r"C:\dir\ x", vec![r"C:\dir\", "x"]),
        ("https://x.y/a_b", vec!["https://x.y/a_b"]),
        // Marks that pair up go.
        ("_all_ **is** ~~not~~ *well*", vec![
            "all", "is", "not", "well",
        ]),
        ("***both***", vec!["both"]),
        // Also before a letter, or inside one word.
        ("**12**ms *12*ms ~~12~~ms", vec!["12ms", "12ms", "12ms"]),
        ("**12 more**s", vec!["12", "mores"]),
        ("un**believ**able", vec!["unbelievable"]),
        ("2**8\nor 2**9", vec!["2**8", "or", "2**9"]),
        ("*.rs or 2*3", vec!["*.rs", "or", "2*3"]),
        ("_a_b", vec!["_a_b"]),
    ] {
        let source = chat_source(&format!(":blue[{text}]"));
        assert_eq!(pictured(&source), words, "{text}: {source}");
    }
}

#[test]
fn a_color_left_open_ends_where_the_next_block_starts() {
    for next in ["- next", "2. next", "# next", "> next", "| next |"] {
        assert_eq!(
            chat_source(&format!("- :green[done\n{next}")),
            format!("- ![done](size:green \"size\")\n{next} [](cursor:)")
        );
    }
}

#[test]
fn a_mark_still_being_written_is_not_shown() {
    for text in ["Tests :", "Tests :gre", "Tests :green", "Tests :green["] {
        assert_eq!(chat_source(text), "Tests [](cursor:)", "{text}");
    }
    for text in ["The result:", "Tests :beig", "Tests `:gre"] {
        assert!(chat_source(text).starts_with(text), "{text}");
    }
}

#[test]
fn an_answer_reads_the_same_streamed_as_whole() {
    let text = "Intro :green[**a b**]\n\n- one\n\n      :big[code]\n\n- :red[two\n- three]\n\n```\n:blue[x]\n\n:blue[y]\n```\n\n:::slam T\nx :big[y]\n\n:::\n\n1. a\n\n    :green[in item] _x_ $5\n\n:orange[$12] end";
    // Draws it at each length, so each goes on from what the last one kept.
    let main = format!(
        r#"local markdown: any = use "chat-markdown"
local TEXT = {}
return mod {{ view = function()
    local streamed = ""
    for to = 1, #TEXT do
        streamed = markdown {{ text = string.sub(TEXT, 1, to), cursor = true }}.text
    end
    return ui.markdown {{ text = tostring(streamed == markdown {{ text = TEXT }}.text .. " [](cursor:)") }}
end }}"#,
        serde_json::to_string(text).unwrap(),
    );
    let dir = folder(&main);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("shell").unwrap();
    let Some(moonframe_core::Node::Markdown(doc)) = slot.view() else {
        panic!("expected markdown: {:?}", slot.error());
    };
    assert_eq!(doc.text, "true");
}

#[test]
fn an_answer_kept_as_a_file_loses_its_marks_but_not_in_code() {
    let code = "```lua\nlocal label = ':green[pass]'\n```\n\nSet `:red[x]` or \\:red[x].\n\n    :blue[code]";
    let text = format!("A :green[**b**\n:big[:red[c]]] [[D]] :tiny[e]\n\n{code}");
    let main = format!(
        r#"local markdown: any = use "chat-markdown"
return mod {{ view = function() return ui.markdown {{ text = markdown {{ plain = {} }} }} end }}"#,
        serde_json::to_string(&text).unwrap(),
    );
    let dir = folder(&main);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("shell").unwrap();
    let Some(moonframe_core::Node::Markdown(doc)) = slot.view() else {
        panic!("expected markdown: {:?}", slot.error());
    };
    assert_eq!(doc.text, format!("A **b**\nc [[D]] :tiny[e]\n\n{code}"));
}

#[test]
fn other_text_with_colons_stays_as_written() {
    for text in [
        "`:big[260]` sets a word larger",
        "http://localhost:big[260]",
        "`:green[pass]` and a list[1], a :beige[word]",
        "a :tiny[word] and std::collections::HashMap",
        ":::warning\nCareful.\n:::",
        "::unknown",
    ] {
        assert_eq!(chat_source(text), format!("{text} [](cursor:)"));
    }
    let code = "```md\n:big[260]\n::confetti\n```";
    assert_eq!(chat_source(code), format!("{code}\n\n[](cursor:)"));
}

#[test]
fn marks_in_indented_code_stay_as_written() {
    let drawn = r#"![260](size:big "size")"#;
    // Code: after a blank line, a heading or more code, and in a list item.
    for text in [
        "So:\n\n    :big[260]\n    ::confetti\n\nDone.",
        "# So\n\t:big[260]\n\nDone.",
        "- One\n\n      :big[260]\n\nDone.",
    ] {
        assert_eq!(chat_source(text), format!("{text} [](cursor:)"));
    }
    // Not code: a paragraph going on, and what an item holds.
    for text in [
        "So\n    :big[260]\n\nDone.",
        "- One\n\n  :big[260]\n\nDone.",
        "- One\n    - :big[260]\n\nDone.",
        "1. One\n\n    :big[260]\n\nDone.",
    ] {
        let expected = text.replace(":big[260]", drawn);
        assert_eq!(chat_source(text), format!("{expected} [](cursor:)"));
    }
}

const LIGHTBOX: &str = r#"
local lightbox = use "lightbox"
return mod {
    init = function() return { log = "" } end,
    update = function(state, msg) logged(state, "unexpected") end,
    view = function(state)
        return shell(state, lightbox { open = true, dismiss = "close", to = "controller",
            pictures = { { src = "demos/scan.jpg", title = "Scan" } }, change = "viewed" })
    end,
}"#;

#[gpui_kit::test]
fn a_lightbox_fits_when_the_window_is_resized(cx: &mut TestAppContext) {
    let mut window = open(cx, LIGHTBOX);
    for (width, height) in [(800., 600.), (480., 320.), (1200., 900.)] {
        window
            .cx
            .simulate_resize(gpui_kit::size(px(width), px(height)));
        window.settle();
        let bounds = window.bounds("lightbox");
        assert!(
            bounds.origin.x >= px(0.) && bounds.origin.y >= px(0.),
            "{bounds:?}"
        );
        assert!(
            bounds.right() <= px(width) && bounds.bottom() <= px(height),
            "{bounds:?}"
        );
        let bar = window.bounds("lightbox-bar");
        assert!(
            bar.origin.y >= px(0.) && bar.bottom() <= px(height),
            "{bar:?}"
        );
    }
}

#[gpui_kit::test]
fn a_lightbox_sends_zoom_changes_to_its_controller(cx: &mut TestAppContext) {
    let dir = folder(LIGHTBOX);
    // Image resolution only permits files within this app's roots.
    let image = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/components/demos/scan.jpg");
    std::fs::create_dir_all(dir.path().join("demos")).unwrap();
    std::fs::copy(image, dir.path().join("demos/scan.jpg")).unwrap();
    let source = LIGHTBOX.replace(
        "demos/scan.jpg",
        dir.path().join("demos/scan.jpg").to_str().unwrap(),
    );
    std::fs::write(dir.path().join("main.luau"), format!("{PRELUDE}{source}")).unwrap();
    std::fs::create_dir_all(dir.path().join("mods/controller")).unwrap();
    std::fs::write(
        dir.path().join("mods/controller/main.luau"),
        r#"
return mod {
    init = function() return { zoom = 0 } end,
    update = function(state, msg) if msg.msg == "viewed" then state.zoom = msg.zoom end end,
    view = function(state) return ui.text { "zoom=" .. state.zoom } end,
}"#,
    )
    .unwrap();
    let mut window = open_in(cx, dir);
    // The last button is 100%, so this exercises the real viewer's change.
    window.click("image-viewer-button");
    let view = window.cx.read_entity(&window.app, |app, _| {
        format!(
            "{:?}",
            app.workspace
                .slot("controller")
                .and_then(|slot| slot.view())
        )
    });
    assert!(view.contains("zoom=1"), "{view}");
    assert!(!window.log().contains("unexpected"), "{}", window.log());
}

#[gpui_kit::test]
fn a_document_card_opens_when_its_preview_link_is_clicked(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
local card = use "document-card"
return mod {
    init = function() return { log = "" } end,
    update = function(state, msg) if msg == "open" then logged(state, "opened") end end,
    view = function(state)
        return shell(state, card { title = "Design", text = "[Design](docs/design.md)", msg = "open" })
    end,
}"#,
    );
    let preview = window.bounds("markdown");
    window.click_at(preview.origin + point(px(12.), px(10.)));
    assert_eq!(window.log(), "|opened");
}
