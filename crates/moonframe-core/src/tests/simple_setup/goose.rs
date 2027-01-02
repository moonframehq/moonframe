use super::*;

#[test]
fn choosing_goose_remembers_it_and_starts_the_local_agent() {
    let (_dir, mut ws) = simple();
    ws.set_host(
        "chat",
        data(&json!({
            "available": true, "default": "codex", "agents": ["codex", "goose"], "cwd": "/mods",
            "controls": {"codex": {"name": "Codex"}, "goose": {"name": "Goose"}},
            "chats": [], "hosts": [], "setup": ready(json!({}))
        })),
    );
    ws.take_outbox();
    ws.send(TALK, TALK, data(&json!({"pick_agent": "goose"})));
    assert!(
        heard(&mut ws)
            .iter()
            .any(|msg| msg.get("prefer_agent") == Some(&"goose".into()))
    );
    assert!(drawn(&ws, TALK).contains("Goose"));
    ws.send(
        TALK,
        TALK,
        data(&json!({"msg": "send", "value": "Hello Goose"})),
    );
    let messages = heard(&mut ws);
    let start = messages
        .iter()
        .find(|msg| msg.get("start").is_some())
        .unwrap();
    assert_eq!(start.get("start"), Some(&"goose".into()));
    assert!(start.get("host").is_none());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
