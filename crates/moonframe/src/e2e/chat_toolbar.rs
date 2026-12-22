//! The shared chat composer fits both an inspector and a full-width pane.

use super::*;

#[gpui_kit::test]
fn composer_actions_fit_at_sidebar_and_full_widths(cx: &mut TestAppContext) {
    // The full width fits the mode, model and effort pickers, the auto-accept
    // button and the actions on one line.
    for width in [300, 380, 480, 1100] {
        let main = r#"
local chat = use "agent-chat"
return mod {
    init = function() return { log = "" } end,
    update = function(state, msg)
        if type(msg) == "table" and msg.prompt then logged(state, msg.prompt) end
    end,
    view = function(state)
        return shell(state, ui.column { width = WIDTH, height = 400,
            chat { id = "test", chat = "c", to = "parent", view = { id = "c", status = "live", view = {
                status = "working", accepts = true, rows = {},
                mode = { current_name = "Bypass Permissions" },
                model = { current_name = "Opus 5.5 (recommended)" },
                effort = { current_name = "High" },
                usage = { text = "47.6k / 1M", cost = "$1.25", percent = 5 },
            } } },
        })
    end,
}"#
        .replace("WIDTH", &width.to_string());
        let mut window = open(cx, &main);
        let composer = window.bounds("agent-chat-composer");
        let actions = window.bounds("agent-chat-actions");
        let picker = window.bounds("dropdown-trigger");
        assert!(composer.size.width <= px(width as f32));
        assert!(actions.size.width > px(0.));
        assert!(composer.contains(&actions.origin));
        assert!(actions.right() <= composer.right() && actions.bottom() <= composer.bottom());
        window.typed("Hello");
        window.click_at(point(actions.right() - px(10.), actions.center().y));
        assert_eq!(window.log(), "|Hello", "Send at width {width}");
        if width == 1100 {
            assert!(actions.origin.y < picker.bottom());
        } else if width <= 380 {
            assert!(actions.origin.y >= picker.bottom());
        }
    }
}

#[gpui_kit::test]
fn questions_keep_their_height_in_a_short_chat(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
local chat = use "agent-chat"
local folder = string.rep("a-long-folder/", 12)
local function ask(id)
    return { id = id, title = "Read " .. folder .. id, options = {
        { id = "always", name = "Yes, and don't ask again for " .. folder, kind = "allow_always", allows = true },
        { id = "no", name = "No", kind = "reject_once", allows = false },
    } }
end
return mod {
    init = function() return { log = "" } end,
    update = function(state, msg)
        if type(msg) == "table" and msg.answer then logged(state, tostring(msg.permission) .. ":" .. msg.option) end
    end,
    view = function(state)
        return shell(state, ui.column { width = 480, height = 280,
            chat { id = "test", chat = "c", to = "parent", view = { id = "c", status = "live", view = {
                status = "working", accepts = true, rows = {},
                permissions = { ask("one"), ask("two"), ask("three") },
            } } },
        })
    end,
}"#,
    );
    let chat = window.bounds("agent-chat");
    let composer = window.bounds("agent-chat-composer");
    assert!(composer.bottom() <= chat.bottom(), "the composer is whole");
    let card = window.bounds("chat-waiting-permission");
    let answer = window.bounds("chat-waiting-answer");
    // The title takes three lines or more here, and the answer is under it.
    assert!(answer.top() - card.top() > px(60.), "{card:?} {answer:?}");
    assert!(answer.bottom() < card.bottom(), "{card:?} {answer:?}");
    // The first is asked first.
    window.click_at(point(answer.center().x, answer.top() + px(6.)));
    assert_eq!(window.log(), "|one:always");
}
