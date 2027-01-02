use {
    super::*,
    crate::{
        auto::tests::provider,
        connection,
        tests::{host, message, replies},
    },
    herdr_chat_protocol::{ClientMessage, Command, SlashCommand, read_frame},
    moonframe_providers::{Event, Native},
};

const FROM: &str = "shell/agent-chat#talk-1";

#[test]
fn private_report_counts_frames_and_tools_without_publishing_or_returning_text() {
    let dir = tempfile::tempdir().unwrap();
    let (host, seen) = host("{}", dir.path());
    let mut chats = provider();
    let mut transcript = Transcript::new("Claude");
    transcript.truncated = true;
    transcript.entries = serde_json::from_value(json!([
        {"id":1,"kind":{"type":"user","text":moonframe_chat_view::frame("secret","🥝"),"note":"private note","files":1}},
        {"id":2,"kind":{"type":"agent","text":"response"}},
        {"id":3,"kind":{"type":"thought","text":"notes"}},
        {"id":4,"kind":{"type":"tool","title":"edit","call_id":"private","content":[
            {"type":"text","text":"done"},
            {"type":"diff","old":"abcd","new":"efgh","path":"/private"}
        ]}}
    ])).unwrap();
    lock(&chats.state).chats[0].transcript = Some(transcript);
    let ask = message(r#"{"inspect_context":true,"chat":"c1","id":{"request":3}}"#);
    chats.receive(&host, FROM, ask.clone());
    let result = &replies(&seen)[0];
    assert_eq!(result["reply"]["request"], 3);
    assert_eq!(result["partial"], true);
    assert_eq!(result["compact"], false);
    assert_eq!(
        result["estimates"],
        json!({
            "instructions": 2, "notes": 3, "prompts": 1, "replies": 2, "reasoning": 2,
            "titles": 1, "results": 1, "changes": 2, "calls": 1, "files": 1, "images": 0, "limited": false
        })
    );
    assert!(!result.to_string().contains("secret"));
    assert!(!result.to_string().contains("private"));
    assert!(
        !seen
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, Event::Published { .. }))
    );

    chats.receive(&host, "window-1/chats-window#list", ask.clone());
    lock(&chats.state).chats[0].owner = "other".into();
    chats.receive(&host, FROM, ask);
    let replies = replies(&seen);
    let [_, list_only, other_owner] = replies.as_slice() else {
        panic!("missing a denial")
    };
    for denied in [list_only, other_owner] {
        assert_eq!(denied["ok"], false);
        assert!(denied.get("estimates").is_none());
    }
}

#[test]
fn only_an_idle_writable_chat_offering_compact_receives_the_bare_command() {
    let chats = provider();
    let ((_, writer), (mut server, _)) = connection::pair();
    let request =
        json!({"chat":"c1","compact_context":true,"id":"ack","files":["draft"],"context":"secret"});
    let send = || handle(&chats.state, FROM, "compact_context", &request);
    let edit = |f: fn(&mut Transcript)| {
        f(lock(&chats.state).chats[0].transcript.as_mut().unwrap());
    };
    lock(&chats.state).chats[0].writer = Some(writer);
    assert!(send().is_err());
    edit(|t| {
        t.commands.push(SlashCommand {
            name: "compact".into(),
            description: String::new(),
            hint: None,
        })
    });
    assert!(handle(&chats.state, "other", "compact_context", &request).is_err());
    edit(|t| t.read_only = true);
    assert!(send().is_err());
    edit(|t| {
        t.read_only = false;
        t.status = Status::Working;
    });
    assert!(send().is_err());
    edit(|t| {
        t.status = Status::Idle;
        t.commands[0].name = "/compact".into();
    });
    assert_eq!(send().unwrap(), None);
    assert!(send().is_err(), "already pending");
    let Some(ClientMessage::Command {
        command: Command::Prompt {
            text, attachments, ..
        },
        ..
    }) = read_frame(&mut server).unwrap()
    else {
        panic!("expected a prompt");
    };
    assert_eq!(text, "/compact");
    assert!(attachments.is_empty());
}
