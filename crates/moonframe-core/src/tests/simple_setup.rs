//! Simple on a computer with no coding agent: the agents to install, what is
//! sent for each, and that a prompt waits for one.
use {
    super::*,
    crate::{AppLayer, Roots},
    serde_json::{Value, json},
};

// keep-sorted start
mod goose;
mod models;
mod windows;
// keep-sorted end

const TALK: &str = "shell/agent-chat#talk-1";
const SETUP: &str = "shell/agent-chat#talk-1/agent-setup#setup";

fn data(value: &Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(value) => (*value).into(),
        Value::Number(number) => Data::Integer(number.as_i64().unwrap()),
        Value::String(text) => text.as_str().into(),
        Value::Array(list) => Data::List(list.iter().map(data).collect()),
        Value::Object(map) => Data::map(map.iter().map(|(key, value)| (key.clone(), data(value)))),
    }
}

fn simple() -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(app),
        None,
        user.path().to_owned(),
    );
    (user, Workspace::open(roots, false))
}

fn publish(ws: &mut Workspace, agents: Value, setup: Value, chats: Value) {
    ws.set_host(
        "chat",
        data(&json!({
            "available": true, "default": "claude", "agents": agents, "cwd": "/mods",
            "chats": chats, "hosts": [], "setup": setup,
        })),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn drawn(ws: &Workspace, slot: &str) -> String {
    ws.slot(slot)
        .and_then(|slot| slot.view())
        .map_or_else(String::new, |view| format!("{view:?}"))
}

/// The actions of the buttons labelled `label`.
fn presses(node: &Node, label: &str, into: &mut Vec<Action>) {
    match node {
        Node::Button(button) if button.label == label => into.extend(button.action.clone()),
        Node::Stack(stack) => {
            for child in &stack.children {
                presses(child, label, into);
            }
        },
        _ => {},
    }
}

/// What the chat provider hears as the first button `label` of `slot` is
/// pressed.
fn press(ws: &mut Workspace, slot: &str, label: &str) -> Vec<Data> {
    let mut found = Vec::new();
    presses(ws.slot(slot).unwrap().view().unwrap(), label, &mut found);
    assert!(!found.is_empty(), "no {label} in {slot}");
    ws.take_outbox();
    ws.dispatch(slot, &found[0]);
    heard(ws)
}

fn heard(ws: &mut Workspace) -> Vec<Data> {
    let out = ws.take_outbox().into_iter();
    out.filter(|(to, ..)| to == "chat")
        .map(|(_, _, msg)| msg)
        .collect()
}

fn ready(rest: Value) -> Value {
    let mut setup =
        json!({ "looked": "ready", "looking": false, "installable": ["claude", "opencode"] });
    for (key, value) in rest.as_object().unwrap() {
        setup[key] = value.clone();
    }
    setup
}

#[test]
fn the_agents_show_only_once_none_was_found() {
    let (_user, mut ws) = simple();
    // Not looked yet: nothing flashes for those who have one.
    publish(
        &mut ws,
        json!([]),
        json!({ "looking": true, "installable": [] }),
        json!([]),
    );
    assert!(ws.slot(SETUP).is_none());
    assert!(drawn(&ws, TALK).contains("Plan a weekend trip"));

    ws.take_outbox();
    publish(&mut ws, json!([]), ready(json!({})), json!([]));
    let card = drawn(&ws, SETUP);
    for name in [
        "Choose an agent to start",
        "Claude",
        "Codex",
        "Antigravity",
        "Goose",
        "goose configure",
        "aaif-goose/goose/releases/download/stable/download_cli.sh",
        "OpenCode",
        "Copilot",
        "Kimi Code",
        "OMP",
        "Pi",
        "Gemini",
        "Muse Code",
    ] {
        assert!(card.contains(name), "{name}");
    }
    assert!(!card.contains("Recommended"));
    assert!(!drawn(&ws, TALK).contains("Plan a weekend trip"));
    // Nothing starts behind it, such as the chat that finds ideas.
    assert!(
        heard(&mut ws)
            .iter()
            .all(|msg| msg.get("start").is_none() && msg.get("warm").is_none())
    );

    publish(
        &mut ws,
        json!([]),
        ready(json!({ "looked": "failed" })),
        json!([]),
    );
    assert!(drawn(&ws, SETUP).contains("Couldn’t look for agents"));

    publish(&mut ws, json!(["codex"]), ready(json!({})), json!([]));
    assert!(ws.slot(SETUP).is_none());
    assert!(drawn(&ws, TALK).contains("Plan a weekend trip"));
}

#[test]
fn a_prompt_waits_for_an_agent_and_is_not_lost() {
    let (_user, mut ws) = simple();
    publish(&mut ws, json!([]), ready(json!({})), json!([]));
    ws.take_outbox();
    let send = data(&json!({ "msg": "send", "value": "Plan my week" }));
    ws.send(TALK, TALK, send.clone());
    assert!(heard(&mut ws).iter().all(|msg| msg.get("start").is_none()));
    let shown = drawn(&ws, TALK);
    assert!(shown.contains("Plan my week") && shown.contains("Your message is kept"));

    // Once there is one it is the user who sends it.
    publish(&mut ws, json!(["claude"]), ready(json!({})), json!([]));
    let shown = drawn(&ws, TALK);
    assert!(shown.contains("Plan my week") && !shown.contains("Your message is kept"));
    ws.take_outbox();
    ws.send(TALK, TALK, data(&json!("send-draft")));
    assert!(heard(&mut ws).iter().any(|msg| msg.get("start").is_some()));
}

#[test]
fn a_prompt_waits_for_the_sign_in_the_card_offers() {
    let (_user, mut ws) = simple();
    let signs_in = ready(json!({ "sign_in": signing_in(json!({ "status": "signed_out" })) }));
    publish(&mut ws, json!(["claude"]), signs_in, json!([]));
    ws.take_outbox();
    let send = data(&json!({ "msg": "send", "value": "Plan my week" }));
    ws.send(TALK, TALK, send);
    assert!(heard(&mut ws).iter().all(|msg| msg.get("start").is_none()));
    let shown = drawn(&ws, TALK);
    assert!(shown.contains("Plan my week") && shown.contains("sign in first"));
    // "Not now" lets it go.
    publish(&mut ws, json!(["claude"]), ready(json!({})), json!([]));
    ws.send(TALK, TALK, data(&json!("send-draft")));
    assert!(heard(&mut ws).iter().any(|msg| msg.get("start").is_some()));
}

#[test]
fn a_packages_words_do_not_hide_the_card() {
    let (_user, mut ws) = simple();
    publish(&mut ws, json!([]), ready(json!({})), json!([]));
    let words =
        json!({ "suggested": { "n": 1, "text": "Plan a trip", "by": "Trips" }, "add": true });
    ws.send(TALK, TALK, data(&words));
    assert!(drawn(&ws, TALK).contains("Plan a trip"));
    assert!(ws.slot(SETUP).is_some());
}

#[test]
fn what_can_be_installed_here_is_and_the_rest_is_a_command() {
    let (_user, mut ws) = simple();
    publish(&mut ws, json!([]), ready(json!({})), json!([]));
    let sent = press(&mut ws, SETUP, "Install");
    assert_eq!(sent[0].get("install"), Some(&"claude".into()));
    let count = |ws: &Workspace, label: &str| {
        let mut found = Vec::new();
        presses(ws.slot(SETUP).unwrap().view().unwrap(), label, &mut found);
        found.len()
    };
    assert_eq!(count(&ws, "Install"), 2);
    press(&mut ws, SETUP, "Install it myself");
    assert_eq!(count(&ws, "Install"), 0);
    assert!(drawn(&ws, SETUP).contains("https://claude.ai/install.sh"));
    assert!(drawn(&ws, SETUP).contains("https://omp.sh/install"));
    press(&mut ws, SETUP, "Install it for me");
    assert_eq!(count(&ws, "Install"), 2);
    // The look that finds what they ran.
    let sent = press(&mut ws, SETUP, "Look again");
    assert_eq!(sent[0].get("refresh"), Some(&true.into()));
    assert!(drawn(&ws, SETUP).contains("No agent found yet."));

    let install = |rest: Value| {
        let mut install = json!({ "agent": "claude", "name": "Claude", "step": "Unpacking…" });
        if rest.is_string() {
            install["error"] = rest;
        }
        ready(json!({ "install": install }))
    };
    publish(&mut ws, json!([]), install(Value::Null), json!([]));
    let card = drawn(&ws, SETUP);
    assert!(card.contains("Installing Claude") && card.contains("Unpacking…"));
    let sent = press(&mut ws, SETUP, "Cancel");
    assert!(sent[0].get("cancel_install").is_some());
    publish(&mut ws, json!([]), install(json!("No network")), json!([]));
    assert!(drawn(&ws, SETUP).contains("No network"));
    let sent = press(&mut ws, SETUP, "Try again");
    assert_eq!(sent[0].get("install"), Some(&"claude".into()));
}

fn signing_in(auth: Value) -> Value {
    json!({ "agent": "claude", "name": "Claude", "auth": auth, "methods": [
        { "id": "oauth", "kind": "browser", "label": "Sign in with Claude" },
        { "id": "api_key", "kind": "token", "label": "Use Anthropic API Key" },
    ] })
}

/// Types `text` in the only field of `slot`'s sign-in and presses `label`.
fn give(ws: &mut Workspace, slot: &str, field: &str, text: &str, label: &str) -> Data {
    ws.send(
        slot,
        slot,
        data(&json!({ "field": field, "secret": true, "value": text })),
    );
    let sent = press(ws, slot, label);
    let state = format!("{:?} {:?}", ws.slot(slot).unwrap().state(), drawn(ws, slot));
    assert!(!state.contains(text), "{state}");
    sent.into_iter().next().unwrap()
}

#[test]
fn signing_in_goes_to_the_provider_for_here_or_for_the_chat() {
    let (_user, mut ws) = simple();
    let offered = |auth: Value| ready(json!({ "sign_in": signing_in(auth) }));
    publish(
        &mut ws,
        json!(["claude"]),
        offered(json!({ "status": "signed_out" })),
        json!([]),
    );
    let form = "shell/agent-chat#talk-1/agent-setup#setup/sign-in#sign-in-claude";
    assert!(ws.slot(form).is_some(), "{}", drawn(&ws, SETUP));
    let sent = press(&mut ws, form, "Sign in with Claude");
    assert_eq!(sent[0].get("sign_in"), Some(&"claude".into()));
    assert_eq!(sent[0].get("method"), Some(&"oauth".into()));
    assert_eq!(sent[0].get("chat"), None);

    press(&mut ws, form, "Use Anthropic API Key");
    let sent = give(&mut ws, form, "token", "sk-ant-hush", "Sign in");
    assert_eq!(sent.get("key"), Some(&"sk-ant-hush".into()));
    assert_eq!(sent.get("method"), Some(&"api_key".into()));
    assert!(!format!("{:?}", ws.slot(SETUP).unwrap().state()).contains("sk-ant-hush"));

    let pending = json!({ "status": "pending", "manual": true, "paste": true, "url": "https://claude.ai/x", "host": "claude.ai" });
    publish(&mut ws, json!(["claude"]), offered(pending), json!([]));
    assert!(drawn(&ws, form).contains("Open the page"));
    let sent = give(&mut ws, form, "code", "code-hush", "Continue");
    assert_eq!(sent.get("sign_in_code"), Some(&"code-hush".into()));
    publish(
        &mut ws,
        json!(["claude"]),
        offered(json!({ "status": "signed_out" })),
        json!([]),
    );
    // From the key's form, back to the ways in.
    press(&mut ws, form, "Back");
    let sent = press(&mut ws, form, "Not now");
    assert_eq!(sent[0].get("cancel_sign_in"), Some(&true.into()));
}

#[test]
fn a_chat_whose_agent_is_signed_out_asks_over_its_box() {
    let (_user, mut ws) = simple();
    publish(&mut ws, json!(["claude"]), ready(json!({})), json!([]));
    ws.send(
        TALK,
        TALK,
        data(&json!({ "msg": "send", "value": "Hello" })),
    );
    let started =
        json!({ "reply": "agent-chat-start", "ok": true, "chat": "c1", "cwd": "/mods/window-1" });
    ws.send("provider:chat", TALK, data(&started));
    let chat = |sign_in: Value| json!([{ "id": "c1", "owner": "shell", "cwd": "/mods/window-1", "status": "live", "sign_in": sign_in }]);
    publish(
        &mut ws,
        json!(["claude"]),
        ready(json!({})),
        chat(Value::Null),
    );
    let slot = "shell/agent-chat#talk-1/agent-setup#sign-in-1";
    assert!(ws.slot(slot).is_none());
    publish(
        &mut ws,
        json!(["claude"]),
        ready(json!({})),
        chat(signing_in(json!({ "status": "signed_out" }))),
    );
    let form = format!("{slot}/sign-in#sign-in-claude");
    let sent = press(&mut ws, &form, "Sign in with Claude");
    assert_eq!(sent[0].get("chat"), Some(&"c1".into()));
    assert_eq!(sent[0].get("method"), Some(&"oauth".into()));
    // A chat's own can't be put away: it can do nothing without.
    assert!(!drawn(&ws, &form).contains("Not now"));
}

/// Its agent has servers that Connections does not list.
#[test]
fn a_chat_that_also_has_sheprds_servers_says_so_until_told() {
    let (_user, mut ws) = simple();
    publish(&mut ws, json!(["claude"]), ready(json!({})), json!([]));
    ws.send(
        TALK,
        TALK,
        data(&json!({ "msg": "send", "value": "Hello" })),
    );
    let started =
        json!({ "reply": "agent-chat-start", "ok": true, "chat": "c1", "cwd": "/mods/window-1" });
    ws.send("provider:chat", TALK, data(&started));
    let chat = |rest: Value| {
        let mut chat =
            json!({ "id": "c1", "owner": "shell", "cwd": "/mods/window-1", "status": "live" });
        for (key, value) in rest.as_object().unwrap() {
            chat[key] = value.clone();
        }
        json!([chat])
    };
    let slot = "shell/agent-chat#talk-1/sheprds-servers#sheprds-c1";
    let show = |ws: &mut Workspace, rest: Value| {
        publish(ws, json!(["claude"]), ready(json!({})), chat(rest));
    };
    show(&mut ws, json!({}));
    assert!(ws.slot(slot).is_none());
    show(&mut ws, json!({ "sheprds": true }));
    assert!(drawn(&ws, slot).contains("MCP servers set up in Sheprd\""));
    show(
        &mut ws,
        json!({ "sheprds": true, "host": { "id": "h1", "name": "studio" } }),
    );
    assert!(drawn(&ws, slot).contains("Update Sheprd on studio"));
    press(&mut ws, slot, "OK");
    assert!(!drawn(&ws, slot).contains("Sheprd"));
}
