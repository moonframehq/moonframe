//! The agent chat: its tool details, and what is picked before its first prompt.
use super::*;

fn detail(node: &Node) -> Option<(&Action, &crate::Text)> {
    if let Node::List(list) = node {
        return list.rows.iter().find_map(detail);
    }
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

fn texts(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Text(text) => out.push(text.text.clone()),
        // An icon's button has no words.
        Node::Button(button) if button.label.is_empty() => {},
        Node::Button(button) => out.push(button.label.clone()),
        Node::Stack(stack) => stack.children.iter().for_each(|child| texts(child, out)),
        Node::List(list) => list.rows.iter().for_each(|child| texts(child, out)),
        _ => {},
    }
}

/// What the chat's request for `title` shows, before and after a click on
/// its "Show all of it", where the call it is about is titled `tool`.
fn request(title: &str, tool: &str) -> (Vec<String>, Vec<String>) {
    request_answered(title, tool, "Yes")
}

/// [`request`], with what the agent calls the answer that allows it.
fn request_answered(title: &str, tool: &str, yes: &str) -> (Vec<String>, Vec<String>) {
    request_from("codex", title, tool, yes)
}

fn request_from(agent: &str, title: &str, tool: &str, yes: &str) -> (Vec<String>, Vec<String>) {
    let main = format!(
        r#"local chat = use "agent-chat"
return mod {{ view = function()
    return chat {{ id = "test", compact = true, view = {{ id = "c", agent = {agent}, status = "live", view = {{
        status = "working", accepts = true,
        rows = {{ {{ type = "tools", key = "e2", live = true, title = "`ls`", current = "`ls`", count = 1, status = "running", items = {{
            {{ type = "tool", id = "a", kind = "execute", title = "`inner call`", status = "running" }} }} }} }},
        permissions = {{ {{ id = 7, title = {title}, tool = {tool}, options = {{
            {{ id = "y", name = {yes}, kind = "allow_once", allows = true }},
            {{ id = "n", name = "No", kind = "reject_once", allows = false }} }} }} }},
    }} }} }}
end }}"#,
        agent = serde_json::to_string(agent).unwrap(),
        title = serde_json::to_string(title).unwrap(),
        tool = serde_json::to_string(tool).unwrap(),
        yes = serde_json::to_string(yes).unwrap(),
    );
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", &main);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let roots = crate::Roots::bundled(root, vec![], crate::AppLayer {
        path: dir.path().into(),
        keep: vec![],
    });
    let mut workspace = Workspace::open(roots, false);
    let chat = "shell/agent-chat#test";
    let shown = |workspace: &Workspace| {
        let mut out = Vec::new();
        texts(workspace.slot(chat).unwrap().view().unwrap(), &mut out);
        out
    };
    let short = shown(&workspace);
    workspace.send(chat, chat, Data::map([("fold", "request-7".into())]));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    (short, shown(&workspace))
}

#[test]
fn moltis_history_approval_keeps_the_disclosure_without_a_repeated_preview() {
    let question = "Share this chat’s history with a new model?";
    let title = format!(
        "{question}\nPrevious · https://old.invalid/v1 · same\n\
         Conversation history, attachments and tool data may be sent to the listed destinations.\n\
         Primary · https://new.invalid/v1 · same\nFallback 1 · https://backup.invalid/v1 · same"
    );
    let allow = "Allow for this chat";
    let (shown, _) = request_from("moltis", &title, question, allow);
    assert!(shown.contains(&title), "{shown:?}");
    assert!(!shown.iter().any(|text| text == question));
    assert!(shown.iter().any(|text| text == allow));
    assert_eq!(shown.iter().filter(|text| *text == "ls").count(), 1);

    // A distinct call preview still matters, even with a common prefix.
    let preview = "Share this chat’s history";
    let (shown, _) = request_from("moltis", &title, preview, allow);
    assert!(shown.iter().any(|text| text == preview));
    let (other, _) = request(&title, question);
    assert!(other.iter().any(|text| text == question));

    // Keep the expand-before-allow guard for long call previews.
    let long = "read_file ".repeat(30);
    let (short, whole) = request_from("moltis", &format!("{long}\nDetails"), &long, allow);
    assert!(short.iter().any(|text| text == "Show all of it"));
    assert!(!short.iter().any(|text| text == allow));
    assert!(whole.iter().any(|text| text == allow));
}

#[test]
fn a_long_request_shows_its_beginning_and_end_until_opened() {
    let command = format!("start {} && rm -rf ~/last", "echo word; ".repeat(60));
    let (short, whole) = request(&format!("`{command}`"), &format!("`{command}`"));
    let shown = short.iter().find(|text| text.starts_with("start")).unwrap();
    assert!(
        shown.len() < 220 && shown.ends_with("rm -rf ~/last"),
        "{shown}"
    );
    assert!(shown.contains(" … "), "{shown}");
    // Once: not as a heading too. And the calls stay folded.
    assert_eq!(
        short.iter().filter(|text| text.contains("rm -rf")).count(),
        1
    );
    assert!(short.iter().any(|text| text == "Run this command?"));
    assert!(
        !short.iter().any(|text| text.contains("inner call")),
        "{short:?}"
    );
    assert_eq!(short.iter().filter(|text| *text == "ls").count(), 1);
    // What the middle does shows before anything allows it.
    let has = |texts: &[String], label: &str| texts.iter().any(|text| text == label);
    assert!(!has(&short, "Yes") && has(&short, "No"), "{short:?}");
    assert!(whole.contains(&command) && has(&whole, "Yes"), "{whole:?}");
    // With no spaces, and characters of many bytes, it is still text.
    let bytes = format!("`{}`", "é".repeat(300));
    let (short, _) = request(&bytes, &bytes);
    assert!(short.iter().any(|text| text.contains("é … é")), "{short:?}");
    // A short one is whole, with nothing to open.
    let (short, _) = request("`cargo test`", "`cargo test`");
    assert!(short.iter().any(|text| text == "cargo test"));
    assert!(has(&short, "Yes") && !has(&short, "Show all of it"));
    // A call that says something else than the command shows too.
    let (short, _) = request("`cargo test`", "Run in the release folder");
    assert!(
        has(&short, "cargo test\nRun in the release folder"),
        "{short:?}"
    );
}

/// The agents a chat may be handed to show while it works too, saying when
/// one can be picked: a menu that doesn't open says nothing.
#[test]
fn the_agent_menu_opens_while_a_turn_runs_and_says_when_it_can_change() {
    for (status, picks) in [("working", false), ("idle", true)] {
        let main = format!(
            r#"local chat = use "agent-chat"
return mod {{ view = function()
    return chat {{ id = "test", compact = true, view = {{ id = "c", status = "live", view = {{
        status = "{status}", accepts = true, rows = {{}}, agents = {{
            {{ id = "claude", name = "Claude", current = true }}, {{ id = "codex", name = "Codex" }} }},
    }} }} }}
end }}"#
        );
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "main.luau", &main);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
        let roots = crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.path().into(),
            keep: vec![],
        });
        let mut workspace = Workspace::open(roots, false);
        let chat = "shell/agent-chat#test";
        workspace.send(chat, chat, Data::map([("open", "agent".into())]));
        let problems = workspace.problems();
        assert!(problems.is_empty(), "{problems:?}");
        let view = workspace.slot(chat).unwrap().view().unwrap();
        let drawn = format!("{view:?}");
        assert!(drawn.contains("Codex"), "{status}");
        assert_eq!(drawn.contains("Once this turn ends"), !picks, "{status}");
        assert_eq!(drawn.contains("switch_agent"), picks, "{status}");
    }
}

/// However long the conversation, only the rows by its end are built; what
/// `agent-chat` does not draw takes no row.
#[test]
fn a_long_conversation_builds_only_its_last_rows() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"local chat = use "agent-chat"
local rows = { { type = "unknown", key = "u" } }
for i = 1, 2000 do table.insert(rows, { type = "user", key = `e{i}`, text = `prompt {i}` }) end
return mod { view = function()
    return chat { id = "test", view = { id = "c", status = "live", view = { status = "idle", accepts = true, rows = rows } } }
end }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let roots = crate::Roots::bundled(root, vec![], crate::AppLayer {
        path: dir.path().into(),
        keep: vec![],
    });
    let workspace = Workspace::open(roots, false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let list = workspace
        .list("shell/agent-chat#test", "transcript")
        .unwrap();
    assert_eq!(
        (list.count, list.rows.len()),
        (2000, crate::ListWindow::FIRST.len)
    );
    let mut out = Vec::new();
    texts(list.rows.last().unwrap(), &mut out);
    assert_eq!(out, ["prompt 2000"]);
}

/// Only what the user typed may run as a `!` command: a suggestion's click
/// sends the same words unmarked.
#[test]
fn only_a_typed_prompt_is_marked_as_typed() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod { view = function()
    return chat {id="test", view={id="c", status="live", view={status="idle", accepts=true, rows={}}}}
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
    let mut sent = |msg: Data| {
        workspace.take_outbox();
        workspace.send("app:test", instance, msg);
        let requests = workspace.take_outbox();
        let prompt = requests
            .iter()
            .find(|(_, _, msg)| msg.get("prompt").is_some());
        prompt.map(|(_, _, msg)| msg.get("typed") == Some(&true.into()))
    };
    let typed = Data::map([("msg", "send".into()), ("value", "!ls".into())]);
    assert_eq!(sent(typed), Some(true));
    assert_eq!(sent(Data::map([("suggest", "!ls".into())])), Some(false));
    // Put in the box by a click, it stays not the user's, even edited there,
    // until the box is emptied.
    let borrowed = Data::map([("edit_next", "!rm -r build".into())]);
    assert_eq!(sent(borrowed), None);
    let edited = Data::map([("msg", "draft".into()), ("value", "!rm -r builds".into())]);
    assert_eq!(sent(edited), None);
    let send = Data::map([("msg", "send".into()), ("value", "!rm -r builds".into())]);
    assert_eq!(sent(send), Some(false));
    // Nothing goes while a pasted text is still being saved.
    let paste = |fields: &[(&str, Data)]| {
        let msg = [("msg", "paste".into()), ("long", true.into())];
        Data::map(msg.into_iter().chain(fields.iter().cloned()))
    };
    let again = || Data::map([("msg", "send".into()), ("value", "why".into())]);
    assert_eq!(sent(paste(&[("saving", true.into())])), None);
    assert_eq!(sent(again()), None);
    // A clicked suggestion stays to be clicked again, not put away.
    assert_eq!(sent(Data::map([("suggest", "go on".into())])), None);
    let file = Data::List(vec!["/tmp/pasted-1.txt".into()]);
    assert_eq!(sent(paste(&[("files", file)])), None);
    assert!(sent(again()).is_some());
}

#[test]
fn an_answer_does_not_repeat_what_the_request_names() {
    let shown = |scope: &str| {
        let name = "my-maps: find place";
        let yes = format!("Yes, and don't ask again for {scope}");
        let (text, buttons) = request_answered(name, name, &yes);
        format!("{text:?} {buttons:?}")
    };
    assert!(!shown("my-maps: find place").contains("again for"));
    assert!(shown("the maps folder").contains("for the maps folder"));
}

/// A long paste is a file in the composer, and may be all there is to send.
#[test]
fn attached_files_send_without_a_message() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod { view = function()
    return chat {id="test", view={id="c", status="live", view={status="idle", accepts=true, rows={}}}}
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
    let file = Data::from("/tmp/pasted-1.txt");
    workspace.send(
        "app:test",
        instance,
        Data::map([("msg", "paste".into()), ("files", Data::List(vec![file]))]),
    );
    workspace.take_outbox();
    workspace.send(
        "app:test",
        instance,
        Data::map([("msg", "send".into()), ("value", "".into())]),
    );
    let requests = workspace.take_outbox();
    assert!(
        requests
            .iter()
            .any(|(_, _, msg)| msg.get("prompt") == Some(&"".into()) && msg.get("files").is_some())
    );
}

/// What the chat sends counts as typed, so no other mod may type in it, even
/// where the mod drawing it takes anyone's messages.
#[test]
fn another_mod_cannot_type_in_a_chat() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod { view = function()
    return chat {id="test", view={id="c", status="live", view={status="idle", accepts=true, rows={}}}}
end }
"#,
    );
    write(
        dir.path(),
        "mods/other/main.luau",
        r#"return mod { view = function() return ui.text "other" end }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut workspace = Workspace::open(
        crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.path().into(),
            keep: vec![],
        }),
        false,
    );
    workspace.take_outbox();
    let typed = Data::map([("msg", "send".into()), ("value", "!ls".into())]);
    workspace.send("other", "shell/agent-chat#test", typed);
    let prompted = |(_, _, msg): &(String, String, Data)| msg.get("prompt").is_some();
    assert!(!workspace.take_outbox().iter().any(prompted));
}

fn composed(kind: &str, value: &str) -> Data {
    Data::map([("msg", kind.into()), ("value", value.into())])
}

/// A composer whose first prompt waits until its agent is known, as it is
/// after `{ known = true }`; where each prompt went: a chat, or `new`.
fn held_back(messages: &[Data]) -> (Workspace, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod {
    init = function() return { deciding = true } end,
    update = function(state, msg)
        if type(msg) == "table" and msg.known then state.deciding = false end
        if type(msg) == "table" and msg.shows then state.chat = msg.shows end
        return state
    end,
    view = function(state) return chat { id = "test", chat = state.chat, deciding = state.deciding, compact = true } end,
}
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open(
        crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.path().into(),
            keep: vec![],
        }),
        false,
    );
    let service = Data::map([
        ("available", true.into()),
        ("default", "codex".into()),
        ("agents", Data::List(vec!["codex".into()])),
        ("chats", Data::List(vec![])),
    ]);
    ws.set_host("chat", service);
    let instance = "shell/agent-chat#test";
    for msg in messages {
        let shells = ["known", "shows"].iter().any(|key| msg.get(key).is_some());
        let to = if shells {
            "shell"
        } else {
            instance
        };
        ws.send(to, to, msg.clone());
        ws.slot(instance).unwrap().view();
    }
    let sent = ws.take_outbox().into_iter();
    let to = sent.filter_map(|(_, _, msg)| match (msg.get("prompt"), msg.get("start")) {
        (Some(_), _) => Some(format!("{:?}", msg.get("chat"))),
        (None, Some(_)) => Some("new".to_owned()),
        (None, None) => None,
    });
    let to = to.collect();
    (ws, to)
}

/// What the composer of [`held_back`] has in `field`, as text.
fn composer(ws: &Workspace, field: &str) -> Option<String> {
    let state = ws.slot("shell/agent-chat#test").unwrap().state();
    let state = state.unwrap().unwrap();
    let value = match field {
        "waiting" => state.get("waiting")?.get("prompt")?,
        field => state.get(field)?,
    };
    match value {
        Data::String(text) => Some(text.to_string()),
        other => Some(format!("{other:?}")),
    }
}

#[test]
fn a_prompt_that_waits_for_its_agent_goes_to_a_new_chat_alone() {
    let waits = |ws: &Workspace| composer(ws, "undecided").is_some();
    let known = || Data::map([("known", true.into())]);
    let idea = || composed("send", "an idea");
    let (ws, sent) = held_back(&[idea()]);
    assert!(waits(&ws) && sent.is_empty(), "{sent:?}");
    let (ws, sent) = held_back(&[idea(), known()]);
    assert!(!waits(&ws));
    assert_eq!(sent, ["new"]);

    // The user opened another chat meanwhile: it is no prompt of that one.
    let opened = Data::map([("shows", "other".into())]);
    let (ws, sent) = held_back(&[idea(), opened, known()]);
    assert!(!waits(&ws) && sent.is_empty(), "{sent:?}");
    assert_eq!(composer(&ws, "draft").as_deref(), Some("an idea"));

    // The user took it back.
    let (ws, sent) = held_back(&[idea(), composed("draft", ""), known()]);
    assert!(!waits(&ws) && sent.is_empty(), "{sent:?}");

    // A pasted text is still being saved as the agent is known.
    let paste = |field: (&'static str, Data)| {
        Data::map([("msg", "paste".into()), ("long", true.into()), field])
    };
    let saving = paste(("saving", true.into()));
    let (ws, sent) = held_back(&[idea(), saving.clone(), known()]);
    assert!(waits(&ws) && sent.is_empty(), "{sent:?}");
    let saved = paste(("files", Data::List(vec!["/tmp/pasted-1.txt".into()])));
    let (ws, sent) = held_back(&[idea(), saving, known(), saved]);
    assert!(!waits(&ws));
    assert_eq!(sent, ["new"]);
}

#[test]
fn words_spoken_before_the_agent_is_known_go_without_the_draft() {
    let known = || Data::map([("known", true.into())]);
    let opened = || Data::map([("shows", "other".into())]);
    let spoken = |words: &str| Data::map([("spoken", words.into())]);
    let half = || composed("draft", "half a");
    // What was said and done, what is sent, and what is left in the box.
    let cases: [(&[Data], Option<&str>, &str); 7] = [
        (&[spoken("go"), known()], Some("go"), ""),
        (&[half(), spoken("go"), known()], Some("go"), "half a"),
        (
            &[half(), spoken("go"), spoken("on"), known()],
            Some("go\non"),
            "half a",
        ),
        // Written on, and then emptied: the words still go.
        (
            &[half(), spoken("go"), composed("draft", ""), known()],
            Some("go"),
            "",
        ),
        // The draft was sent too, before them or after: all of it goes.
        (
            &[composed("send", "an idea"), spoken("go"), known()],
            Some("an idea\ngo"),
            "",
        ),
        (
            &[
                half(),
                spoken("go"),
                composed("send", "half a day"),
                known(),
            ],
            Some("go\nhalf a day"),
            "",
        ),
        // Not to another chat, nor lost.
        (
            &[half(), spoken("go"), opened(), known()],
            None,
            "half a\ngo",
        ),
    ];
    for (messages, prompt, draft) in cases {
        let (ws, sent) = held_back(messages);
        assert_eq!(sent.len(), usize::from(prompt.is_some()), "{messages:?}");
        assert_eq!(composer(&ws, "waiting").as_deref(), prompt, "{messages:?}");
        assert_eq!(
            composer(&ws, "draft").as_deref(),
            Some(draft),
            "{messages:?}"
        );
        assert_eq!(composer(&ws, "undecided"), None, "{messages:?}");
    }
}
