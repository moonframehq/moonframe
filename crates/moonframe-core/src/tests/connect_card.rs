//! `connect-card`: the question above the chat's composer before the app's
//! agents read an account of the user's.
use super::*;

const TALK: &str = "shell/agent-chat#talk";

fn asks(asks: Vec<Data>) -> Data {
    Data::map([("asks", Data::List(asks))])
}

/// The actions of the buttons labelled `label`, anywhere in the chat.
fn presses(node: &Node, label: &str, into: &mut Vec<Action>) {
    let Node::Stack(stack) = node else {
        if let Node::Button(button) = node
            && button.label == label
        {
            into.extend(button.action.clone());
        }
        return;
    };
    for child in &stack.children {
        presses(child, label, into);
    }
}

fn press(ws: &mut Workspace, label: &str) -> Vec<(String, String, Data)> {
    let mut found = Vec::new();
    presses(ws.slot(TALK).unwrap().view().unwrap(), label, &mut found);
    assert_eq!(found.len(), 1, "{label}");
    ws.dispatch(TALK, &found[0]);
    let mut out = ws.take_outbox();
    out.retain(|(to, ..)| to == "connections");
    out.into_iter()
        .map(|(to, from, msg)| (to.to_string(), from.to_string(), msg))
        .collect()
}

#[test]
fn the_chat_asks_and_its_answer_goes_to_the_provider() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod { view = function()
    return ui.column { chat { id = "talk" }, chat { id = "launcher", asks = false } }
end }
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open(crate::Roots::new([root, dir.path().to_owned()]), false);
    let shown = |ws: &Workspace| {
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        format!("{:?}", ws.slot(TALK).unwrap().view().unwrap())
    };
    assert!(!shown(&ws).contains("connect-card"));

    let ask = |others: bool| {
        Data::map([
            ("id", 7.into()),
            ("title", "This Mac's calendars".into()),
            ("promise", "It can't change your events.".into()),
            ("others", others.into()),
        ])
    };
    ws.set_host("connections", asks(vec![ask(false)]));
    let view = shown(&ws);
    // Where what is read goes is said before the answer.
    for text in [
        "Use this Mac's calendars?",
        "goes to the company that runs its model. It can't change your events.",
    ] {
        assert!(view.contains(text), "{text}");
    }
    assert!(!view.contains("Others…"), "there is no other");
    // A chat with no room for it leaves it to the others.
    let launcher = ws.slot("shell/agent-chat#launcher").unwrap();
    assert!(!format!("{:?}", launcher.view().unwrap()).contains("connect-card"));
    for (label, yes) in [("Connect", true), ("Not Now", false)] {
        let sent = press(&mut ws, label);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, TALK);
        let answer = sent[0].2.get("answer").unwrap();
        // Whole, as the provider reads it.
        assert_eq!(answer.get("ask"), Some(&Data::Integer(7)));
        assert_eq!(answer.get("yes"), Some(&yes.into()));
    }

    ws.set_host("connections", asks(vec![ask(true)]));
    let sent = press(&mut ws, "Others…");
    assert_eq!(sent[0].2.get("settings"), Some(&true.into()));
    ws.set_host("connections", asks(vec![]));
    assert!(!shown(&ws).contains("connect-card"));
}
