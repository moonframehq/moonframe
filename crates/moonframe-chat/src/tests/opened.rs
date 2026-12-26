//! The steps of a chat's sub-agents, shared of those a view has open.
use {
    super::*,
    herdr_chat_protocol::{Tool, ToolKind, ToolStatus},
};

fn call(id: u64, call: &str, kind: ToolKind, parent: Option<&str>) -> Entry {
    Entry {
        id: EntryId(id),
        kind: EntryKind::Tool(Tool {
            call_id: call.to_owned(),
            content: Vec::new(),
            kind,
            locations: Vec::new(),
            parent: parent.map(str::to_owned),
            started_ms: None,
            status: ToolStatus::Completed,
            title: call.to_owned(),
        }),
    }
}

#[test]
fn only_the_steps_of_an_open_one_are_shared() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(
        dir.path(),
        r#"{ "starters": ["chat", "other"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#,
    );
    chats.receive(&host, "chat", message(r#"{ "start": "claude" }"#));
    let id = replies(&seen)[0]["chat"].as_str().unwrap().to_owned();
    let mut transcript = Transcript::new("Claude");
    transcript.entries = vec![
        call(1, "look", ToolKind::Subagent, None),
        call(2, "read", ToolKind::Read, Some("look")),
    ];
    lock(&chats.state).chat_mut(&id).unwrap().transcript = Some(transcript);
    let mut send = |from: &str, text: String| {
        chats.receive(&host, from, message(&text));
        published(&seen)["chats"][0]["view"].clone()
    };
    let view = send("chat", format!(r#"{{ "focus": "{id}" }}"#));
    assert_eq!(view["subagents"][0]["label"], "look");
    assert!(view.get("opened").is_none());
    let open = format!(r#"{{ "open_subagent": "look", "chat": "{id}" }}"#);
    // Another mod's chat is not its to look into.
    assert!(send("other", open.clone()).get("opened").is_none());
    let view = send("chat/subagent-details#look", open);
    assert_eq!(view["opened"][0]["steps"][0]["title"], "read");
    let view = send(
        "chat",
        format!(r#"{{ "close_subagent": "look", "chat": "{id}" }}"#),
    );
    assert!(view.get("opened").is_none());
}
