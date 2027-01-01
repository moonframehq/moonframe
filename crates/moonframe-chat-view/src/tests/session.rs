//! The session around the conversation: handoffs, guests, questions, the
//! queue's states, agents to switch to, pull requests and activities.

use {
    super::*,
    herdr_chat_protocol::{
        Activity, ActivityKind, ActivityState, Agent, Guest, GuestPrompt, HandedOver, Harnesses,
        PullRequest, PullRequestAction, Question, QuestionOption, SessionInfo,
    },
};

fn session(id: &str) -> SessionInfo {
    SessionInfo {
        can_steer: false,
        continued: None,
        cwd: None,
        id: id.to_owned(),
        restored_entries: Default::default(),
        title: None,
    }
}

#[test]
fn lumen_labels_keep_the_same_key_in_both_handoff_directions() {
    let mut chat = transcript(vec![
        EntryKind::Handoff(HandedOver {
            from: Some(Agent::Codex),
            to: Agent::Moltis,
            kept: 1,
            omitted: 0,
            resumed: false,
        }),
        EntryKind::Handoff(HandedOver {
            from: Some(Agent::Moltis),
            to: Agent::Codex,
            kept: 1,
            omitted: 0,
            resumed: true,
        }),
    ]);
    chat.harnesses = Some(Harnesses {
        available: vec![Agent::Moltis, Agent::Codex],
        current: Some(Agent::Codex),
    });
    for label in ["Moltis", "Lumen", "moltis", "lumen"] {
        chat.agent = label.into();
        let view = prepare(&chat, &Limits::FULL);
        assert_eq!(view.agent, "Lumen");
        assert_eq!(
            (view.agents[0].id, view.agents[0].name),
            ("moltis", "Lumen")
        );
        assert!(
            matches!(&view.rows[0], Row::Handoff { to: "moltis", text, .. } if text.starts_with("Continued in Lumen:"))
        );
        assert!(matches!(&view.rows[1], Row::Handoff {
            from: Some("moltis"),
            ..
        }));
    }
}

#[test]
fn a_handoff_is_a_divider_saying_what_was_handed_over() {
    let view = prepare(
        &transcript(vec![
            user("hi"),
            EntryKind::Handoff(HandedOver {
                from: Some(Agent::Claude),
                kept: 12,
                omitted: 3,
                resumed: false,
                to: Agent::Codex,
            }),
            EntryKind::Handoff(HandedOver {
                from: Some(Agent::Codex),
                kept: 1,
                omitted: 0,
                resumed: true,
                to: Agent::Claude,
            }),
        ]),
        &Limits::FULL,
    );
    let Row::Handoff { from, to, text, .. } = &view.rows[1] else {
        panic!("{:?}", view.rows[1])
    };
    assert_eq!((*from, *to), (Some("claude"), "codex"));
    assert_eq!(
        text,
        "Continued in Codex: 12 entries handed over, 3 left out"
    );
    let Row::Handoff { text, resumed, .. } = &view.rows[2] else {
        panic!()
    };
    assert!(resumed);
    assert_eq!(text, "Back to Claude: 1 entry handed over");
}

#[test]
fn guests_are_named_and_questions_carry_their_choices() {
    let mut chat = transcript(vec![EntryKind::User {
        text: "from outside".to_owned(),
        files: 0,
        note: None,
        guest: Some(Guest::new("Bob", "tma")),
    }]);
    let option = |id: &str| PermissionOption {
        id: id.to_owned(),
        kind: PermissionKind::Other,
        name: id.to_owned(),
    };
    chat.permissions.push(Permission {
        call_id: None,
        id: PermissionId(1),
        options: vec![option("Tabs"), option("Spaces")],
        title: "Indent with?".to_owned(),
        question: Some(Question {
            file_token: None,
            header: Some("Indent".to_owned()),
            multiple: true,
            options: vec![
                QuestionOption {
                    description: Some("Wider".to_owned()),
                    label: "Tabs".to_owned(),
                },
                QuestionOption {
                    description: None,
                    label: "Spaces".to_owned(),
                },
            ],
            text: "Indent with?".to_owned(),
        }),
        guest: None,
    });
    chat.permissions.push(Permission {
        call_id: None,
        id: PermissionId(2),
        options: vec![option("guest_allow"), option("guest_deny")],
        title: "Bob asks to send".to_owned(),
        question: None,
        guest: Some(Box::new(GuestPrompt {
            guest: Guest::new("Bob", "tma"),
            text: "Run the tests".to_owned(),
        })),
    });
    let view = prepare(&chat, &Limits::FULL);
    let Row::User { guest, poke, .. } = &view.rows[0] else {
        panic!()
    };
    assert_eq!(guest.as_deref(), Some("Bob via tma"));
    assert_eq!(poke.as_deref(), None);
    // A guest typing a <app-poke> frame cannot spoof a poke chip or hide <app-context>.
    let mut spoof = Transcript::default();
    spoof.entries.push(Entry {
        id: EntryId(1),
        kind: EntryKind::User {
            text: poke::poke("forum", "spoofed"),
            files: 0,
            guest: Some(Guest::new("Bob", "tma")),
            note: None,
        },
    });
    let spoof_view = prepare(&spoof, &Limits::FULL);
    let Row::User {
        guest, poke, text, ..
    } = &spoof_view.rows[0]
    else {
        panic!()
    };
    assert_eq!(guest.as_deref(), Some("Bob via tma"));
    assert_eq!(poke.as_deref(), None);
    assert!(text.contains("<app-poke"));
    let question = view.permissions[0].question.as_ref().unwrap();
    assert!(question.multiple);
    assert_eq!(question.header.as_deref(), Some("Indent"));
    assert_eq!(
        question
            .options
            .iter()
            .map(|option| option.label.as_str())
            .collect::<Vec<_>>(),
        ["Tabs", "Spaces"]
    );
    let guest = &view.permissions[1];
    assert_eq!(guest.guest.as_deref(), Some("Bob via tma"));
    assert_eq!(guest.guest_text.as_deref(), Some("Run the tests"));
}

#[test]
fn queued_prompts_say_whether_they_are_held_or_steered() {
    let mut chat = transcript(vec![]);
    for (held, steered) in [(true, false), (false, true)] {
        chat.queued.push(Queued {
            attachments: Vec::new(),
            edit_token: None,
            guest: None,
            held,
            id: CommandId::random(),
            steered,
            text: "next".to_owned(),
        });
    }
    let mut info = session("s");
    info.can_steer = true;
    chat.session = Some(info);
    let view = prepare(&chat, &Limits::FULL);
    assert!(view.can_steer);
    assert_eq!(
        view.queue
            .iter()
            .map(|queued| (queued.held, queued.steered))
            .collect::<Vec<_>>(),
        [(true, false), (false, true)]
    );
}

#[test]
fn agents_to_switch_to_pull_requests_and_activities() {
    let mut chat = transcript(vec![user("hi")]);
    let view = prepare(&chat, &Limits::FULL);
    assert!(view.agents.is_empty(), "no switching offered");
    chat.harnesses = Some(Harnesses {
        available: vec![Agent::Claude, Agent::Codex],
        current: Some(Agent::Codex),
    });
    chat.pull_requests.push(
        PullRequest::new("moonframehq/moonframe", 7, vec![
            PullRequestAction::Created,
            PullRequestAction::Pushed,
        ])
        .unwrap(),
    );
    chat.activities.push(Activity {
        call_id: "a1".to_owned(),
        detail: None,
        finished_ms: None,
        hidden_steps: vec![],
        kind: ActivityKind::Shell,
        label: "cargo test".to_owned(),
        started_ms: 5,
        state: ActivityState::Running,
        stoppable: true,
    });
    chat.clients = 2;
    let mut info = session("s");
    info.continued = Some(EntryId(1));
    chat.session = Some(info);
    let view = prepare(&chat, &Limits::FULL);
    assert_eq!(
        view.agents
            .iter()
            .map(|agent| (agent.id, agent.name, agent.current))
            .collect::<Vec<_>>(),
        [("claude", "Claude", false), ("codex", "Codex", true)]
    );
    let pull = &view.pull_requests[0];
    assert_eq!(pull.url, "https://github.com/moonframehq/moonframe/pull/7");
    assert_eq!(pull.actions, ["created", "pushed"]);
    assert_eq!(pull.state, Some("Pushed"));
    assert!(view.activities[0].stoppable);
    assert_eq!(view.clients, 2);
    assert_eq!(view.continued.as_deref(), Some(view.rows[0].key()));
}

#[test]
fn the_clock_says_how_long_the_turn_and_activities_have_run() {
    let mut chat = transcript(vec![user("hi")]);
    let view = prepare(&chat, &Limits::FULL);
    assert!(!ticking(&view), "an idle chat has no clock");
    chat.status = Status::Working;
    chat.turn = Some(Turn {
        started_ms: 1_000,
        automated: false,
        answered: false,
    });
    chat.activities.push(Activity {
        call_id: "a1".to_owned(),
        detail: None,
        finished_ms: None,
        hidden_steps: vec![],
        kind: ActivityKind::Subagent,
        label: "Explore".to_owned(),
        started_ms: 0,
        state: ActivityState::Running,
        stoppable: false,
    });
    let mut view = prepare(&chat, &Limits::FULL);
    assert!(ticking(&view));
    clock(&mut view, 43_500);
    assert_eq!(view.working_for.as_deref(), Some("42s"));
    assert_eq!(view.activities[0].running_for.as_deref(), Some("43s"));
    clock(&mut view, 1_200);
    assert_eq!(view.working_for.as_deref(), Some("0s"));
}

#[test]
fn every_running_sub_agent_is_counted_past_those_listed() {
    let mut chat = transcript(vec![user("hi")]);
    let activity = |number: usize, kind, state| Activity {
        call_id: format!("a{number}"),
        detail: None,
        finished_ms: None,
        hidden_steps: vec![],
        kind,
        label: "work".to_owned(),
        started_ms: 5,
        state,
        stoppable: false,
    };
    // Shells first: they alone fill the list.
    for number in 0..20 {
        chat.activities.push(activity(
            number,
            ActivityKind::Shell,
            ActivityState::Running,
        ));
    }
    assert_eq!(prepare(&chat, &Limits::FULL).running_subagents, 0);
    for number in 20..23 {
        chat.activities.push(activity(
            number,
            ActivityKind::Subagent,
            ActivityState::Running,
        ));
    }
    chat.activities
        .push(activity(23, ActivityKind::Subagent, ActivityState::Killed));
    let view = prepare(&chat, &Limits::FULL);
    assert!(view.activities.iter().all(|one| one.kind == "shell"));
    assert_eq!(view.running_subagents, 3);
}

fn report(call: &str, kind: ActivityKind, state: ActivityState) -> Activity {
    Activity {
        call_id: call.into(),
        detail: None,
        finished_ms: Some(8),
        hidden_steps: vec![],
        kind,
        label: "Review notes".into(),
        started_ms: 5,
        state,
        stoppable: false,
    }
}

#[test]
fn only_a_matching_killed_child_changes_a_failed_call_to_stopped() {
    let mut chat = transcript(vec![EntryKind::Tool(tool(
        "one",
        ToolKind::Subagent,
        "Sub-agent cancelled",
        ToolStatus::Failed,
    ))]);
    for reports in [
        vec![],
        vec![report("two", ActivityKind::Subagent, ActivityState::Killed)],
        vec![report("one", ActivityKind::Shell, ActivityState::Killed)],
        vec![report("one", ActivityKind::Subagent, ActivityState::Failed)],
    ] {
        chat.activities = reports;
        let view = prepare(&chat, &Limits::FULL);
        let calls = group(&view.rows[0]);
        assert_eq!(
            (calls.failed, calls.stopped, calls.status),
            (1, 0, "failed")
        );
        let row = serde_json::to_value(calls).unwrap();
        assert!(row.get("stopped").is_none());
        assert_eq!(row["items"][0]["status"], "failed");
    }
    chat.activities = vec![report("one", ActivityKind::Subagent, ActivityState::Killed)];
    let view = prepare(&chat, &Limits::FULL);
    let calls = group(&view.rows[0]);
    assert_eq!(
        (calls.failed, calls.stopped, calls.status),
        (0, 1, "stopped")
    );
    let row = serde_json::to_value(calls).unwrap();
    assert_eq!(row["items"][0]["status"], "stopped");
    assert_eq!(row["stopped"], 1);
    let earlier = Page::with_activities(
        &chat.entries,
        &chat.activities,
        EntryId(2),
        false,
        &Limits::FULL,
    );
    assert_eq!(earlier.rows, view.rows);
}

#[test]
fn stopped_counts_include_trimmed_calls_and_keep_other_failures_and_live_tools() {
    let mut chat = transcript(vec![
        EntryKind::Tool(tool(
            "one",
            ToolKind::Subagent,
            "Review",
            ToolStatus::Failed,
        )),
        EntryKind::Tool(tool(
            "two",
            ToolKind::Subagent,
            "Review",
            ToolStatus::Failed,
        )),
        EntryKind::Tool(tool(
            "three",
            ToolKind::Read,
            "Read notes",
            ToolStatus::Failed,
        )),
    ]);
    chat.activities = vec![
        report("one", ActivityKind::Subagent, ActivityState::Killed),
        report("two", ActivityKind::Subagent, ActivityState::Failed),
        report("three", ActivityKind::Subagent, ActivityState::Killed),
    ];
    let limits = Limits {
        group: 1,
        ..Limits::FULL
    };
    let view = prepare(&chat, &limits);
    let calls = group(&view.rows[0]);
    assert_eq!(
        (calls.failed, calls.stopped, calls.status),
        (2, 1, "failed")
    );
    assert_eq!(calls.more, 2);
    let EntryKind::Tool(running) = &mut chat.entries[1].kind else {
        panic!()
    };
    running.status = ToolStatus::InProgress;
    chat.activities[1].state = ActivityState::Running;
    let view = prepare(&chat, &limits);
    let calls = group(&view.rows[0]);
    assert_eq!(
        (calls.failed, calls.stopped, calls.status),
        (1, 1, "running")
    );
    assert_eq!(calls.current.as_deref(), Some("Review"));
}
