use {
    super::*,
    crate::{clock, prepare},
    herdr_chat_protocol::{ActivityKind, Entry, EntryId},
};

fn user(text: &str) -> EntryKind {
    EntryKind::User {
        text: text.to_owned(),
        files: 0,
        note: None,
        guest: None,
    }
}

fn call(id: &str, kind: ToolKind, status: ToolStatus, answer: &str) -> Tool {
    Tool {
        call_id: id.to_owned(),
        content: vec![ToolContent::Text {
            text: answer.to_owned(),
        }],
        kind,
        locations: Vec::new(),
        parent: None,
        started_ms: None,
        status,
        title: format!("Look into {id}"),
    }
}

fn agent(id: &str, status: ToolStatus, answer: &str) -> EntryKind {
    EntryKind::Tool(call(id, ToolKind::Subagent, status, answer))
}

fn step(parent: &str, status: ToolStatus) -> EntryKind {
    EntryKind::Tool(Tool {
        parent: Some(parent.to_owned()),
        ..call("step", ToolKind::Read, status, "")
    })
}

fn activity(id: &str, state: ActivityState, finished_ms: Option<u64>) -> Activity {
    Activity {
        hidden_steps: Vec::new(),
        call_id: id.to_owned(),
        detail: Some("Read a.rs".to_owned()),
        finished_ms,
        kind: ActivityKind::Subagent,
        label: format!("Look into {id}"),
        started_ms: 1_000,
        state,
        stoppable: finished_ms.is_none(),
    }
}

fn transcript(kinds: Vec<EntryKind>, activities: Vec<Activity>) -> Transcript {
    let mut transcript = Transcript::new("Claude");
    transcript.status = Status::Idle;
    transcript.activities = activities;
    transcript.entries = (1..)
        .zip(kinds)
        .map(|(id, kind)| Entry {
            id: EntryId(id),
            kind,
        })
        .collect();
    transcript
}

#[test]
fn each_is_listed_under_its_prompt_with_how_it_went() {
    use ToolStatus::{Completed, Failed, InProgress};
    let chat = transcript(
        vec![
            user("Plan the trip\nwith care"),
            agent("routes", Completed, "## Found\nNorth is **faster**."),
            agent("weather", Failed, "No answer"),
            user(&crate::frame("looking at a map", "Now the food")),
            agent("lunch", InProgress, ""),
            agent("dinner", Completed, "Async agent launched successfully."),
            agent("wine", Completed, "Async agent launched successfully."),
            agent("dessert", InProgress, ""),
        ],
        vec![
            activity("routes", ActivityState::Finished, Some(81_000)),
            activity("lunch", ActivityState::Running, None),
            activity("dinner", ActivityState::Running, None),
        ],
    );
    let mut view = prepare(&chat, &Limits::FULL);
    clock(&mut view, 6_000);
    let told: Vec<_> = view
        .subagents
        .iter()
        .map(|one| {
            (
                one.call_id.as_str(),
                one.status,
                one.detail.as_deref(),
                one.took.as_deref(),
                one.prompt.as_deref(),
            )
        })
        .collect();
    assert_eq!(told, [
        (
            "routes",
            "done",
            Some("Found North is faster."),
            Some("1m 20s"),
            Some("Plan the trip")
        ),
        ("weather", "failed", Some("No answer"), None, None),
        (
            "lunch",
            "running",
            Some("Read a.rs"),
            Some("5s"),
            Some("Now the food")
        ),
        // Its call is over, and it is not.
        ("dinner", "running", Some("Read a.rs"), Some("5s"), None),
        // Nobody tells how it ended.
        ("wine", "unknown", None, None, None),
        // The turn is over, so nothing runs it.
        ("dessert", "stopped", None, None, None),
    ]);
    let ended = |at: usize| view.subagents[at].ended_ms;
    assert_eq!((ended(0), ended(2)), (Some(81_000), None));
    assert_eq!(view.subagents[0].turn, view.subagents[1].turn);
    assert_ne!(view.subagents[1].turn, view.subagents[2].turn);
}

#[test]
fn none_runs_once_its_program_is_gone() {
    let mut chat = transcript(vec![agent("a", ToolStatus::InProgress, "")], vec![
        activity("a", ActivityState::Running, None),
    ]);
    chat.status = Status::Working;
    let mut view = prepare(&chat, &Limits::FULL);
    assert_eq!(view.subagents[0].status, "running");
    stop(&mut view);
    clock(&mut view, 9_000);
    let one = &view.subagents[0];
    assert_eq!((one.status, one.stoppable), ("stopped", false));
    assert_eq!(one.took, None, "no clock runs on");
}

#[test]
fn more_than_a_transcript_keeps_activities_of_are_listed_the_newest_first_to_stay() {
    let kinds = (0..50)
        .map(|at| agent(&format!("a{at}"), ToolStatus::Completed, "ok"))
        .collect();
    let chat = transcript(kinds, Vec::new());
    assert_eq!(prepare(&chat, &Limits::FULL).subagents.len(), 50);
    let view = prepare(&chat, &Limits {
        subagents: 20,
        ..Limits::FULL
    });
    assert_eq!((view.subagents.len(), view.subagents_before), (20, 30));
    assert_eq!(view.subagents.last().unwrap().call_id, "a49");
    // A chat in a list has no use for them.
    assert!(prepare(&chat, &Limits::SHORT).subagents.is_empty());
}

#[test]
fn the_steps_of_one_are_its_own_with_its_result() {
    let mut kinds = vec![
        agent("a", ToolStatus::Completed, "All *good*"),
        agent("b", ToolStatus::InProgress, "partial"),
        step("b", ToolStatus::InProgress),
    ];
    kinds.extend((0..MAX_STEPS + 2).map(|_| step("a", ToolStatus::Completed)));
    let chat = transcript(kinds, Vec::new());
    let a = steps(&chat, "a").unwrap();
    assert_eq!((a.steps.len(), a.earlier), (MAX_STEPS, 2));
    assert_eq!(a.result.as_deref(), Some("All *good*"));
    let b = steps(&chat, "b").unwrap();
    assert_eq!((b.steps.len(), b.steps[0].status), (1, "running"));
    assert_eq!(b.result, None, "it has not answered yet");
    assert_eq!(steps(&chat, "step"), None, "a step is no sub-agent");
}

/// What listing them adds to preparing a long chat's view, and one's steps:
/// `cargo test --release -p moonframe-chat-view subagents_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn subagents_cost() {
    let answer = "Some **bold** words about `code`.\n".repeat(200);
    let mut kinds = Vec::new();
    for at in 0..40 {
        kinds.push(user("prompt"));
        kinds.push(agent(&format!("a{at}"), ToolStatus::Completed, &answer));
        kinds.extend((0..64).map(|_| step(&format!("a{at}"), ToolStatus::Completed)));
    }
    let chat = transcript(kinds, Vec::new());
    let time = |name: &str, run: &dyn Fn()| {
        let mut took: Vec<_> = (0..500)
            .map(|_| {
                let started = std::time::Instant::now();
                run();
                started.elapsed()
            })
            .collect();
        took.sort();
        println!("{name}: p50 {:?}, p95 {:?}", took[250], took[475]);
    };
    let without = Limits {
        subagents: 0,
        ..Limits::FULL
    };
    time("without", &|| drop(prepare(&chat, &without)));
    time("with", &|| drop(prepare(&chat, &Limits::FULL)));
    time("steps of one", &|| drop(steps(&chat, "a39")));
}
