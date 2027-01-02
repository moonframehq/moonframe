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

fn child(id: &str) -> herdr_chat_protocol::Activity {
    use herdr_chat_protocol::{Activity, ActivityKind, ActivityState};
    Activity {
        call_id: id.to_owned(),
        kind: ActivityKind::Subagent,
        state: ActivityState::Running,
        detail: Some("Running · fixture-model".into()),
        label: format!("Check {id}"),
        started_ms: 1_000,
        finished_ms: None,
        hidden_steps: vec![],
        stoppable: true,
    }
}

#[test]
fn stop_only_the_live_reported_child_even_with_a_permission_pending() {
    use herdr_chat_protocol::{ActivityState, ClientMessage, Status, read_frame};
    let dir = tempfile::tempdir().unwrap();
    let (chats, _, mut peer) = auto::tests::windowed(dir.path());
    let mut transcript = Transcript::new("Moltis");
    transcript.status = Status::Working;
    transcript.permissions = serde_json::from_value(json!([
        {"id":17,"title":"Read a file","options":[]}
    ]))
    .unwrap();
    let mut old = child("read-only");
    old.stoppable = false;
    let mut done = child("done");
    done.state = ActivityState::Finished;
    transcript.activities = vec![child("one"), child("two"), old, done];
    {
        let mut state = lock(&chats.state);
        let chat = state.chat_mut("c1").unwrap();
        chat.agent = "moltis".into();
        chat.transcript = Some(transcript);
    }
    let stop = |from: &str, call: &str| {
        chats.command(
            from,
            "c1",
            Command::StopActivity {
                call_id: call.into(),
            },
            json!("stop"),
            "stop_activity",
        )
    };
    let from = "shell/agent-chat#talk-1/subagents-pill#subagents-c1";
    for call in ["done", "read-only", "unknown"] {
        assert!(stop(from, call).is_err());
    }
    assert!(stop("window-1", "one").is_err());
    stop(from, "two").unwrap();
    let take = |peer: &mut sheprd_client::private_endpoint::Reader| {
        let Some(ClientMessage::Command {
            command: Command::StopActivity { call_id },
            ..
        }) = read_frame(peer).unwrap()
        else {
            panic!("expected only a single stop");
        };
        call_id
    };
    assert_eq!(take(&mut peer), "two");
    {
        let mut state = lock(&chats.state);
        let chat = state.chat_mut("c1").unwrap();
        let t = chat.transcript.as_mut().unwrap();
        assert!(t.activity("one").unwrap().is_running());
        assert_eq!(t.permissions[0].id.0, 17);
        t.activities[1].state = ActivityState::Killed;
        t.status = Status::Idle;
    }
    assert!(stop(from, "two").is_err());
    stop(from, "one").unwrap();
    assert_eq!(take(&mut peer), "one");
    lock(&chats.state).chats[0].phase = Phase::Reconnecting;
    assert!(stop(from, "one").is_err());
    assert!(lock(&chats.state).chats[0].held.is_empty());
}

#[test]
fn background_lifecycle_outlasts_the_launch_tool_and_ends_on_disconnect() {
    use {
        herdr_chat_protocol::{ActivityState, ToolContent},
        moonframe_chat_view::Limits,
    };
    let mut chat = room::tests::busy(1, 0, Phase::Live);
    chat.agent = "moltis".into();
    let t = chat.transcript.as_mut().unwrap();
    let mut entry = call(1, "job", ToolKind::Subagent, None);
    let EntryKind::Tool(tool) = &mut entry.kind else {
        panic!()
    };
    tool.content.push(ToolContent::Text {
        text: "launch receipt".into(),
    });
    t.entries.push(entry);
    let mut job = child("job");
    job.label = "Background · Review".into();
    t.activities = vec![job, child("outside-tool-list")];
    let state = Mutex::new(State::default());
    lock(&state).chats.push(chat);
    subagents::handle(
        &state,
        (None, "shell"),
        "open_subagent",
        &json!({"open_subagent":"job","chat":"c1"}),
    )
    .unwrap();
    let mut state = lock(&state);
    let chat = &mut state.chats[0];
    let shown = |chat: &Chat| {
        project::shown(chat, &Limits::FULL, None, 6_000)[0]
            .1
            .clone()
    };
    let view = shown(chat);
    let listed = &view["subagents"];
    assert_eq!(listed[0]["status"], "running");
    assert_eq!(listed[0]["took"], "5s");
    assert_eq!(listed[1]["call_id"], "outside-tool-list");
    assert!(view["opened"][0].get("result").is_none());
    let one = Limits {
        subagents: 1,
        ..Limits::FULL
    };
    let bounded = project::shown(chat, &one, None, 6_000);
    assert_eq!(bounded[0].1["subagents"][0]["call_id"], "job");
    let finished = &mut chat.transcript.as_mut().unwrap().activities[0];
    finished.state = ActivityState::Finished;
    finished.detail = Some("Completed · use spawn_result".into());
    let complete = shown(chat);
    assert_eq!(complete["subagents"][0]["status"], "done");
    assert_eq!(
        complete["subagents"][0]["detail"],
        "Completed · use spawn_result"
    );
    assert!(complete["opened"][0].get("result").is_none());
    let bounded = project::shown(chat, &one, None, 6_000);
    assert_eq!(bounded[0].1["subagents"][0]["call_id"], "outside-tool-list");
    let finished = &mut chat.transcript.as_mut().unwrap().activities[0];
    finished.state = ActivityState::Killed;
    finished.detail = Some("Stopped".into());
    let view = shown(chat);
    assert_eq!(view["subagents"][0]["status"], "stopped");
    assert_eq!(view["subagents"][0]["detail"], "Stopped");
    assert!(view["subagents"][0].get("stoppable").is_none());
    assert_eq!(view["subagents"][1]["stoppable"], true);
    chat.phase = Phase::Reconnecting;
    assert!(shown(chat)["subagents"][1].get("stoppable").is_none());
    chat.phase = Phase::Ended("gone".into());
    let ended = shown(chat);
    assert_eq!(ended["subagents"][1]["status"], "stopped");
    assert_eq!(ended["subagents"][1]["detail"], "Interrupted");
    assert!(ended.get("running_subagents").is_none());
    assert_eq!(ended["activities"], json!([]));
}
