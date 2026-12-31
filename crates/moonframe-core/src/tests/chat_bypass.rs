//! How a chat stops asking: the button beside an agent's question, and the
//! note that says where else to, the first time one asks.
use super::*;

const CHAT: &str = "shell/agent-chat#a";
const LABEL: &str = "Bypass permissions in this chat";

/// Two chats whose agents ask, each with `view` over the usual fields, and a
/// third, `c`, once `app.late` is there.
fn asking(view: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"local chat = use "agent-chat"
local function talk(id, app)
    local view = {
        status = "working", accepts = true, rows = {},
        mode = { id = "mode", name = "Mode", send = "mode", kind = "select", current = "default", current_name = "Ask first", choices = {
            { id = "default", name = "Ask first" }, { id = "bypassPermissions", name = "Never ask", free = true } } },
        permissions = { { id = 7, title = "Write a.luau", options = {
            { id = "y", name = "Yes", kind = "allow_once", allows = true },
            { id = "n", name = "No", kind = "reject_once", allows = false } } } },
    }
    for key, value in (VIEW) :: any do view[key] = value or nil end
    return chat { id = id, view = { id = id, status = "live", view = view } }
end
return mod { view = function(_, app) return ui.row { talk("a", app), talk("b", app), app.late and talk("c", app) } end }"#;
    write(dir.path(), "main.luau", &main.replace("VIEW", view));
    let workspace = launch(dir.path(), &Memory::default());
    (dir, workspace)
}

/// Opens the app in `dir` with what `memory` kept.
fn launch(dir: &Path, memory: &Memory) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let app = crate::AppLayer {
        path: dir.into(),
        keep: vec![],
    };
    let workspace = Workspace::open_with(
        crate::Roots::bundled(root, vec![], app),
        false,
        Some(Box::new(memory.clone())),
    );
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    workspace
}

/// What a click on the button in `node` sends.
fn button(node: &Node) -> Option<&Action> {
    match node {
        Node::Button(button) if button.label == LABEL => button.action.as_ref(),
        Node::Stack(stack) => stack.children.iter().find_map(button),
        _ => None,
    }
}

fn offered(ws: &Workspace) -> Option<Action> {
    button(ws.slot(CHAT).unwrap().view().unwrap()).cloned()
}

/// What the × of the note in `chat` sends, none while there is no note.
fn note(ws: &Workspace, chat: &str) -> Option<Action> {
    fn find(node: &Node) -> Option<Action> {
        let Node::Stack(stack) = node else {
            return None;
        };
        let class = &stack.look.class;
        if class.iter().any(|class| class == "chat-bypass-close") {
            return stack.action.clone();
        }
        stack.children.iter().find_map(find)
    }
    find(ws.slot(chat).unwrap().view().unwrap())
}

/// What was sent to the chat provider with `key`.
fn told(ws: &mut Workspace, key: &str) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter();
    sent.filter_map(|(_, _, msg)| msg.get(key).cloned())
        .collect()
}

#[test]
fn the_button_picks_the_mode_that_never_asks() {
    let (_dir, mut ws) = asking("{}");
    let action = offered(&ws).unwrap();
    ws.take_outbox();
    ws.dispatch(CHAT, &action);
    assert_eq!(told(&mut ws, "mode"), ["bypassPermissions".into()]);
}

#[test]
fn an_agent_without_such_a_mode_is_accepted_by_itself() {
    let (_dir, mut ws) = asking("{ mode = false }");
    let action = offered(&ws).unwrap();
    assert!(note(&ws, CHAT).is_some());
    ws.take_outbox();
    ws.dispatch(CHAT, &action);
    assert_eq!(told(&mut ws, "auto_accept"), [true.into()]);
}

/// A request that can only be allowed for good.
const ALWAYS: &str =
    r#"options = { { id = "always", name = "Always", kind = "allow_always", allows = true } }"#;

#[test]
fn auto_accept_is_offered_where_it_can_only_allow_for_good() {
    let (_dir, ws) = asking(&format!(
        "{{ mode = false, permissions = {{ {{ id = 7, title = \"Go\", {ALWAYS} }} }} }}"
    ));
    assert!(offered(&ws).is_some());
}

#[test]
fn only_an_agents_request_offers_it() {
    let one = |more: &str| {
        format!(
            "{{ permissions = {{ {{ id = 7, title = \"Go\", options = {{ {{ id = \"y\", name = \"Yes\", kind = \"allow_once\", allows = true }} }}, {more} }} }} }}"
        )
    };
    let long = format!("title = \"`{}`\"", "rm -rf build ".repeat(30));
    for (what, view) in [
        ("auto-accepting", "{ auto_accept = true }".to_owned()),
        (
            "a guest's prompt",
            one("guest = \"Ada\", guest_text = \"Hi\""),
        ),
        (
            "a question",
            one("question = { text = \"Which?\", options = {} }"),
        ),
        (
            "a plan's answers",
            one(
                "picks_mode = true, options = { { id = \"plan-default\", name = \"Yes\", kind = \"allow_once\", allows = true } }",
            ),
        ),
        (
            "what only the user may allow",
            one(
                "options = { { id = \"turn\", name = \"Yes\", kind = \"other\", allows = false } }",
            ),
        ),
        ("what a mode does not allow for good", one(ALWAYS)),
        ("a request not shown whole", one(&long)),
    ] {
        let (_dir, ws) = asking(&view);
        assert!(offered(&ws).is_none(), "{what}");
    }
}

#[test]
fn the_note_shows_until_the_first_question_is_answered() {
    let (_dir, mut ws) = asking("{}");
    let other = "shell/agent-chat#b";
    assert!(note(&ws, CHAT).is_some());
    assert!(note(&ws, other).is_some());
    answer(&mut ws);
    assert!(note(&ws, CHAT).is_none());
    // The other chat heard.
    assert!(note(&ws, other).is_none());
    // The button stays.
    assert!(offered(&ws).is_some());
}

#[test]
fn a_chat_opened_later_shows_no_note_either() {
    let late = "shell/agent-chat#c";
    // Before anything is known, it does.
    let (dir, mut ws) = asking("{}");
    ws.set_host("late", true.into());
    assert!(note(&ws, late).is_some());

    let memory = Memory::default();
    let mut ws = launch(dir.path(), &memory);
    let close = note(&ws, CHAT).unwrap();
    ws.dispatch(CHAT, &close);
    // The first launch never draws `c`, so only the topic can tell it.
    drop(ws);
    let mut ws = launch(dir.path(), &memory);
    assert!(note(&ws, CHAT).is_none());
    ws.set_host("late", true.into());
    assert!(offered(&ws).is_some(), "they still ask");
    assert!(note(&ws, late).is_none());
}

#[test]
fn no_note_shows_while_no_agent_asks() {
    let (_dir, ws) = asking("{ permissions = {} }");
    assert!(note(&ws, CHAT).is_none());
    assert!(offered(&ws).is_none());
}

#[test]
fn closing_the_note_closes_it_in_every_chat() {
    let (_dir, mut ws) = asking("{}");
    let close = note(&ws, CHAT).unwrap();
    ws.dispatch(CHAT, &close);
    assert!(note(&ws, CHAT).is_none());
    assert!(note(&ws, "shell/agent-chat#b").is_none());
    assert!(offered(&ws).is_some(), "it still asks");
}

/// The first row or button that sends `key`.
fn choice(node: &Node, key: &str) -> Option<Action> {
    match node {
        Node::Popover(popover) => popover
            .anchor
            .iter()
            .find_map(|node| choice(node, key))
            .or_else(|| choice(&popover.content, key)),
        Node::Stack(stack) => stack
            .action
            .as_ref()
            .filter(|action| matches!(action, Action::Send { msg, .. } if msg.get(key).is_some()))
            .cloned()
            .or_else(|| stack.children.iter().find_map(|node| choice(node, key))),
        Node::Button(button) => button
            .action
            .as_ref()
            .filter(|action| matches!(action, Action::Send { msg, .. } if msg.get(key).is_some()))
            .cloned(),
        _ => None,
    }
}

/// Clicks the first answer to what the agent asks.
fn answer(ws: &mut Workspace) {
    let first = choice(ws.slot(CHAT).unwrap().view().unwrap(), "answer").unwrap();
    ws.dispatch(CHAT, &first);
}

#[test]
fn an_answer_the_note_never_showed_for_keeps_it_to_come() {
    let allow = r#"{ id = "y", name = "Yes", kind = "allow_once", allows = true }"#;
    for (what, more) in [
        ("a guest's prompt", r#"guest = "Ada", guest_text = "Hi""#),
        ("a plan", "picks_mode = true"),
    ] {
        let (_dir, mut ws) = asking(&format!(
            "{{ permissions = app.late and {{ {{ id = 8, title = \"Go\", options = {{ {allow} }} }} }} or {{ {{ id = 7, title = \"Go\", options = {{ {allow} }}, {more} }} }} }}"
        ));
        assert!(note(&ws, CHAT).is_none(), "{what}");
        ws.take_outbox();
        answer(&mut ws);
        assert_eq!(told(&mut ws, "permission"), [Data::Integer(7)], "{what}");
        // The next request is the first one it is for.
        ws.set_host("late", true.into());
        assert!(note(&ws, CHAT).is_some(), "{what}");
    }
}

#[test]
fn a_question_with_choices_keeps_the_note_to_come() {
    let (_dir, mut ws) = asking("{}");
    let answered = Data::map([
        ("answer_question", Data::Integer(7)),
        ("answers", Data::List(vec![])),
    ]);
    ws.send(CHAT, CHAT, answered);
    assert!(note(&ws, CHAT).is_some());
}

/// An agent whose mode is a setting, with an id of its own.
const SETTING: &str = r#"{ mode = { id = "permission", name = "Permission", send = "setting", kind = "select", current = "default", current_name = "Ask first", choices = {
    { id = "default", name = "Ask first" }, { id = "bypassPermissions", name = "Never ask", free = true } } } }"#;

#[test]
fn a_mode_that_is_a_setting_ends_the_note_too() {
    let (_dir, mut ws) = asking(SETTING);
    assert!(note(&ws, CHAT).is_some());
    let action = offered(&ws).unwrap();
    ws.take_outbox();
    ws.dispatch(CHAT, &action);
    assert_eq!(told(&mut ws, "setting"), ["permission".into()]);
    assert!(note(&ws, CHAT).is_none());
    assert!(note(&ws, "shell/agent-chat#b").is_none());
}

#[test]
fn picking_the_mode_under_the_box_ends_the_note() {
    for (view, key) in [
        ("{}", "pick:mode:mode"),
        (SETTING, "pick:modesetting:permission"),
    ] {
        let (_dir, mut ws) = asking(view);
        ws.send(CHAT, CHAT, Data::map([("open", "mode".into())]));
        assert!(note(&ws, CHAT).is_some(), "only opened");
        let choice = choice(ws.slot(CHAT).unwrap().view().unwrap(), key).unwrap();
        ws.dispatch(CHAT, &choice);
        assert!(note(&ws, CHAT).is_none(), "{view}");
    }
}

#[test]
fn another_setting_keeps_the_note() {
    let (_dir, mut ws) = asking("{}");
    let model = Data::map([("pick:setting:model", "small".into())]);
    ws.send(CHAT, CHAT, model);
    assert!(note(&ws, CHAT).is_some());
}
