//! The token indicator of a real agent-chat, with replies delivered as
//! provider:chat would deliver them, in both composer layouts.
use super::*;

const CHAT: &str = "shell/agent-chat#test";

fn workspace(dir: &Path, compact: bool) -> Workspace {
    write(
        dir,
        "main.luau",
        &format!(
            r#"
local chat = use "agent-chat"
return mod {{ view = function() return chat {{ id = "test", chat = "c", compact = {compact} }} end }}
"#
        ),
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open(
        crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.into(),
            keep: vec![],
        }),
        false,
    );
    ws.set_host("chat", service("idle", true));
    ws.take_outbox();
    ws
}

fn service(status: &str, usage: bool) -> Data {
    let usage = if usage {
        Data::map([
            ("used", Data::Integer(1234)),
            ("size", Data::Integer(4000)),
            ("percent", Data::Integer(30)),
            ("text", "1.2k / 4k".into()),
            ("cost", "$0.42".into()),
        ])
    } else {
        Data::Nil
    };
    let view = Data::map([
        ("status", status.into()),
        ("accepts", true.into()),
        ("usage", usage),
        ("rows", Data::List(vec![])),
    ]);
    let chat = Data::map([
        ("id", "c".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    Data::map([
        ("available", true.into()),
        ("chats", Data::List(vec![chat])),
    ])
}

fn view(ws: &Workspace) -> &Node {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.slot(CHAT).unwrap().view().unwrap()
}

fn find<'a>(node: &'a Node, field: &str) -> Option<&'a Action> {
    let matches = |action: Option<&'a Action>| {
        action
            .filter(|action| matches!(action, Action::Send { msg, .. } if msg.get(field).is_some()))
    };
    match node {
        Node::Stack(stack) => matches(stack.action.as_ref())
            .or_else(|| stack.children.iter().find_map(|child| find(child, field))),
        Node::Popover(pop) => pop
            .anchor
            .iter()
            .find_map(|child| find(child, field))
            .or_else(|| pop.open.then(|| find(&pop.content, field)).flatten()),
        Node::Button(button) if !button.disabled => matches(button.action.as_ref()),
        _ => None,
    }
}

fn click(ws: &mut Workspace, field: &str) -> Data {
    let action = find(view(ws), field)
        .unwrap_or_else(|| panic!("missing {field}"))
        .clone();
    ws.dispatch(CHAT, &action);
    let out = ws.take_outbox();
    let [(to, from, msg)] = &out[..] else {
        panic!("expected a single request, got {out:?}")
    };
    assert_eq!((to.as_str(), from.as_str()), ("chat", CHAT));
    assert_eq!(msg.get(field), Some(&true.into()));
    assert_eq!(msg.get("chat"), Some(&"c".into()));
    assert!(msg.get("prompt").is_none() && msg.get("files").is_none());
    msg.get("id").unwrap().clone()
}

fn answer(ws: &mut Workspace, reply: Data, compact: bool) {
    let estimates = Data::map(
        [
            "instructions",
            "notes",
            "prompts",
            "replies",
            "reasoning",
            "titles",
            "results",
            "changes",
            "calls",
            "images",
            "files",
        ]
        .map(|key| (key, Data::Integer(7))),
    );
    ws.send(
        "provider:chat",
        CHAT,
        Data::map([
            ("reply", reply),
            ("ok", true.into()),
            ("chat", "c".into()),
            ("estimates", estimates),
            ("partial", true.into()),
            ("compact", compact.into()),
        ]),
    );
}

#[test]
fn live_meter_and_private_snapshot_survive_refresh_without_sending_the_draft() {
    for compact in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = workspace(dir.path(), compact);
        ws.send(
            CHAT,
            CHAT,
            Data::map([("msg", "draft".into()), ("value", "my draft".into())]),
        );
        ws.take_outbox();
        let first = click(&mut ws, "inspect_context");
        let drawn = format!("{:?}", view(&ws));
        assert!(drawn.contains("2766 remaining") && drawn.contains("$0.42"));
        let refresh = click(&mut ws, "inspect_context");
        answer(&mut ws, refresh, true);
        answer(&mut ws, first, false);
        assert!(!format!("{:?}", view(&ws)).contains("App instructions"));
        let action = find(view(&ws), "context_group").unwrap().clone();
        ws.dispatch(CHAT, &action);
        ws.send(CHAT, CHAT, Data::map([("context_group", "tools".into())]));
        assert!(ws.take_outbox().is_empty());
        let drawn = format!("{:?}", view(&ws));
        for text in [
            "estimated tokens",
            "App instructions",
            "≈ 7",
            "Only part",
            "Tool activity",
            "Text results",
            "File changes",
        ] {
            assert!(drawn.contains(text), "{text}");
        }
        ws.set_host("chat", service("working", true));
        assert!(find(view(&ws), "compact_context").is_none());
        ws.set_host("chat", service("idle", true));
        let _ = click(&mut ws, "compact_context");
        let drawn = format!("{:?}", view(&ws));
        assert!(drawn.contains("my draft") && !drawn.contains("estimated tokens"));
    }
}

#[test]
fn missing_usage_still_opens_and_unsupported_compaction_is_absent() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = workspace(dir.path(), true);
    ws.set_host("chat", service("idle", false));
    let reply = click(&mut ws, "inspect_context");
    answer(&mut ws, reply, false);
    let drawn = format!("{:?}", view(&ws));
    assert!(drawn.contains("hasn’t reported") && drawn.contains("doesn’t offer /compact"));
    assert!(!drawn.contains("Compact now"));
    ws.send(CHAT, CHAT, Data::map([("open", "".into())]));
    assert!(!format!("{:?}", view(&ws)).contains("estimated tokens"));
}
