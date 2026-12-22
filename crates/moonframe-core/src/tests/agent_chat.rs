//! The agent chat: its tool details, and what is picked before its first prompt.
use super::*;

fn detail(node: &Node) -> Option<(&Action, &crate::Text)> {
    let Node::Stack(stack) = node else {
        return None;
    };
    if let Some(action) = &stack.action
        && let Some(Node::Stack(column)) = stack.children.first()
        && let Some(Node::Text(text)) = column.children.first()
        && stack
            .extras
            .tooltip
            .as_deref()
            .is_some_and(|label| label.ends_with("output"))
    {
        return Some((action, text));
    }
    stack.children.iter().find_map(detail)
}

#[test]
fn clicking_preview_requests_original_text_and_clicking_again_collapses() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod { view = function()
    local item = {type="tool", id="call", output_key="e2", title="Search", detail="preview"}
    local group = {type="tools", key="e2", live=true, items={item}}
    return chat {id="test", view={id="c", status="live", view={status="idle", accepts=true, rows={group}}}}
end }
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut workspace = Workspace::open(
        crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.path().into(),
            keep: vec![],
        }),
        false,
    );
    let instance = "shell/agent-chat#test";
    let inspect = |workspace: &Workspace, expected: &str, lines| {
        let slot = workspace.slot(instance).unwrap();
        let (action, text) = detail(slot.view().unwrap()).unwrap();
        assert_eq!(text.text, expected);
        assert!(text.wrap);
        assert_eq!(text.lines, lines);
        action.clone()
    };
    let expand = inspect(&workspace, "preview", Some(3));
    workspace.dispatch(instance, &expand);
    let requests = workspace.take_outbox();
    let (provider, from, msg) = requests
        .iter()
        .find(|(_, _, msg)| msg.get("tool_output").is_some())
        .unwrap();
    assert_eq!(provider, "chat");
    assert_eq!(from, instance);
    assert_eq!(msg.get("tool_output"), Some(&"e2".into()));
    workspace.send(
        "provider:chat",
        from,
        Data::map([
            ("reply", msg.get("id").unwrap().clone()),
            ("ok", true.into()),
            ("text", "original text".into()),
        ]),
    );
    let collapse = inspect(&workspace, "original text", None);
    workspace.dispatch(instance, &collapse);
    inspect(&workspace, "preview", Some(3));
}

#[test]
fn running_tool_expands_live_detail_and_fetches_only_after_finishing() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod {
    init = function()
        return { status = "running", detail = "step 1" }
    end,
    update = function(state, msg)
        if type(msg) == "table" and msg.step then
            state.status = msg.status or state.status
            state.detail = msg.detail or state.detail
            return state
        end
        return nil
    end,
    view = function(state)
        local item = {
            type = "tool",
            id = "call",
            output_key = "e2",
            status = state.status,
            title = "Run",
            detail = state.detail,
        }
        local group = { type = "tools", key = "e2", live = true, items = { item } }
        return chat {
            id = "test",
            view = { id = "c", status = "live", view = { status = "idle", accepts = true, rows = { group } } },
        }
    end,
}
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut workspace = Workspace::open(
        crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.path().into(),
            keep: vec![],
        }),
        false,
    );
    let instance = "shell/agent-chat#test";
    let inspect = |workspace: &Workspace, expected: &str, lines| {
        let slot = workspace.slot(instance).unwrap();
        let (action, text) = detail(slot.view().unwrap()).unwrap();
        assert_eq!(text.text, expected);
        assert_eq!(text.lines, lines);
        action.clone()
    };

    // Expanding while running does not fetch fixed pages and tracks live detail updates.
    let expand = inspect(&workspace, "step 1", Some(3));
    workspace.dispatch(instance, &expand);
    assert!(
        workspace
            .take_outbox()
            .iter()
            .all(|(_, _, msg)| msg.get("tool_output").is_none()),
        "running tool should not fetch fixed pages"
    );
    inspect(&workspace, "step 1", None);

    workspace.send(
        "test",
        "shell",
        Data::map([("step", true.into()), ("detail", "step 1\nstep 2".into())]),
    );
    inspect(&workspace, "step 1\nstep 2", None);

    // Once the tool finishes, it shows the final preview and clicking fetches full output.
    workspace.send(
        "test",
        "shell",
        Data::map([
            ("step", true.into()),
            ("status", "done".into()),
            ("detail", "final preview".into()),
        ]),
    );
    let fetch_click = inspect(&workspace, "final preview", Some(3));
    workspace.dispatch(instance, &fetch_click);
    let requests = workspace.take_outbox();
    let (_, from, msg) = requests
        .iter()
        .find(|(_, _, msg)| msg.get("tool_output").is_some())
        .unwrap();
    workspace.send(
        "provider:chat",
        from,
        Data::map([
            ("reply", msg.get("id").unwrap().clone()),
            ("ok", true.into()),
            ("text", "complete output".into()),
            ("more", true.into()),
        ]),
    );
    inspect(&workspace, "complete output", None);
}

/// The action of the first stack or button whose message carries `key`.
fn sends<'a>(node: &'a Node, key: &str) -> Option<&'a Action> {
    let found = |action: Option<&'a Action>| {
        action.filter(|action| matches!(action, Action::Send { msg, .. } if msg.get(key).is_some()))
    };
    match node {
        Node::Stack(stack) => found(stack.action.as_ref())
            .or_else(|| stack.children.iter().find_map(|node| sends(node, key))),
        Node::Button(button) => found(button.action.as_ref()),
        _ => None,
    }
}

#[test]
fn a_model_picked_before_the_first_prompt_starts_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod { view = function() return chat { id = "test", cwd = "/work" } end }
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut workspace = Workspace::open(
        crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.path().into(),
            keep: vec![],
        }),
        false,
    );
    let lua = mlua::Lua::new();
    let service = lua
        .load(
            r#"
local function pickers(name, model)
    return { name = name, settings = {}, model = {
        id = "model", name = "Model", send = "setting", kind = "select", current = model, current_name = model,
        choices = { { id = model, name = model }, { id = "small", name = "Small One" } } } }
end
return { available = true, agents = { "claude", "codex" }, default = "claude", chats = {},
    controls = { claude = pickers("Claude", "opus"), codex = pickers("Codex", "gpt") } }"#,
        )
        .eval()
        .unwrap();
    workspace.set_host("chat", Data::read(&service).unwrap());
    let instance = "shell/agent-chat#test";
    let drawn =
        |workspace: &Workspace| format!("{:?}", workspace.slot(instance).unwrap().view().unwrap());
    assert!(
        drawn(&workspace).contains("\"opus\""),
        "{}",
        drawn(&workspace)
    );

    let send = |workspace: &mut Workspace, msg: Data| workspace.send(instance, instance, msg);
    send(
        &mut workspace,
        Data::map([("open", "model".into()), ("picks_for", "claude".into())]),
    );
    send(
        &mut workspace,
        Data::map([("pick:setting:model", "small".into())]),
    );
    assert!(drawn(&workspace).contains("Small One"));
    let slot = workspace.slot(instance).unwrap();
    let auto = sends(slot.view().unwrap(), "auto_accept").unwrap().clone();
    workspace.dispatch(instance, &auto);
    // Another agent has its own picks, and the first keeps the ones made.
    send(&mut workspace, Data::map([("pick_agent", "codex".into())]));
    assert!(drawn(&workspace).contains("\"gpt\""));
    send(&mut workspace, Data::map([("pick_agent", "claude".into())]));

    workspace.take_outbox();
    send(
        &mut workspace,
        Data::map([("msg", "send".into()), ("value", "Hello".into())]),
    );
    let outbox = workspace.take_outbox();
    let (_, _, start) = outbox
        .iter()
        .find(|(_, _, msg)| msg.get("start").is_some())
        .unwrap();
    assert_eq!(start.get("start"), Some(&"claude".into()));
    assert_eq!(start.get("auto_accept"), Some(&true.into()));
    let settings = start.get("settings").unwrap();
    assert_eq!(settings.get("model"), Some(&"small".into()));
}
