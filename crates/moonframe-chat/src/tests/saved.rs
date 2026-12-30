//! What the store keeps of a chat for the next launch.

use super::*;

/// The next launch still tells the app's MCP servers from an agent's own.
#[test]
fn the_servers_a_chat_was_given_are_saved() {
    let dir = tempfile::tempdir().unwrap();
    let saved = ["1000-1", "1000-2"]
        .map(|id| json!({ "id": id, "owner": "chat", "agent": "claude", "cwd": "/" }));
    let [mut with, older] = saved;
    with["given"] = json!(["plugin-brain"]);
    with["sheprds"] = true.into();
    // Where it was before its agent ran, wherever that leads now.
    with["folder"] = json!("/work");
    let store = dir.path().join("chats.json");
    std::fs::write(&store, json!({ "chats": [with, older] }).to_string()).unwrap();
    let settings = r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#;
    for _ in 0..2 {
        let (chats, _host, _seen) = chats(dir.path(), settings);
        let state = lock(&chats.state);
        assert_eq!(state.chat("1000-1").unwrap().given, ["plugin-brain"]);
        assert!(state.chat("1000-2").unwrap().given.is_empty());
        assert!(state.chat("1000-1").unwrap().sheprds && !state.chat("1000-2").unwrap().sheprds);
        let folder = |id| state.chat(id).unwrap().folder.clone();
        assert_eq!(
            (folder("1000-1"), folder("1000-2")),
            (Some("/work".into()), None)
        );
        chats.save(&state);
    }
}
