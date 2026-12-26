use {
    super::*,
    crate::Data,
    herdr_chat_protocol::{Entry, EntryId, TurnSummary},
};

/// A chat after `kinds`, with ids from 1, waiting for a prompt.
fn chat(kinds: &[EntryKind]) -> Transcript {
    let mut transcript = Transcript::new("Claude");
    transcript.status = Status::Idle;
    for (kind, id) in kinds.iter().zip(1..) {
        transcript.entries.push(Entry {
            id: EntryId(id),
            kind: kind.clone(),
        });
    }
    transcript
}

fn prompt(text: String) -> EntryKind {
    EntryKind::User {
        text,
        files: 0,
        note: None,
        guest: None,
    }
}

fn user(text: &str) -> EntryKind {
    prompt(tell(Sender::User, text))
}

fn by_auto(text: &str) -> EntryKind {
    prompt(tell(Sender::Auto, text))
}

fn agent(next: &str) -> EntryKind {
    EntryKind::Agent {
        text: format!("Done.\n::next {next}"),
    }
}

fn turn(end: TurnEnd) -> EntryKind {
    EntryKind::Turn(
        serde_json::from_value::<TurnSummary>(json!({ "end": end, "duration_ms": 1000 })).unwrap(),
    )
}

fn view(window: Option<u64>, from: &str) -> View {
    (Origin::from(window), from.to_owned())
}

fn next(auto: &Auto, chat: &Transcript) -> (Stage, Option<String>) {
    let (stage, send) = auto.look(chat, false, Instant::now());
    (stage, send.map(|(_, step)| step))
}

#[test]
fn it_sends_the_first_suggestion_of_an_agent_that_heard_of_it() {
    let told = chat(&[user("Go"), agent("Add stops"), turn(TurnEnd::Done)]);
    let (stage, send) = next(&Auto::default(), &told);
    assert_eq!(send.as_deref(), Some("Add stops"));
    assert_eq!(stage, Stage::Working {
        step: "Add stops".to_owned(),
        count: 1
    });
    // An agent that was not told may suggest what only the user may do.
    let untold = [prompt("Go".to_owned()), agent("Merge it")];
    assert_eq!(next(&Auto::default(), &chat(&untold)), (Stage::Idle, None));
    // Unless the user saw it as they turned Auto on.
    let seen = Auto::new(Some(&chat(&untold)));
    assert_eq!(next(&seen, &chat(&untold)).1.as_deref(), Some("Merge it"));
}

#[test]
fn a_turn_running_as_it_is_turned_on_is_not_followed() {
    let mut running = chat(&[prompt("Go".to_owned()), agent("Merge it")]);
    running.status = Status::Working;
    let auto = Auto::new(Some(&running));
    assert_eq!(next(&auto, &running), (Stage::Watching, None));
    running.status = Status::Idle;
    assert_eq!(next(&auto, &running), (Stage::Idle, None));
}

#[test]
fn a_draft_a_sent_step_and_a_command_send_nothing() {
    let ready = chat(&[user("Go"), agent("Add stops")]);
    let now = Instant::now();
    assert_eq!(Auto::default().look(&ready, true, now), (Stage::Held, None));
    let sent = Auto {
        sent: Some((Sender::Auto, "e2".to_owned(), now)),
        ..Auto::default()
    };
    assert!(matches!(
        sent.look(&ready, false, now),
        (Stage::Working { .. }, None)
    ));
    assert_eq!(
        sent.look(&ready, false, now + START),
        (Stage::Stopped("unsent"), None)
    );
    let command = chat(&[user("Go"), agent("/clear")]);
    assert_eq!(next(&Auto::default(), &command), (Stage::Idle, None));
}

#[test]
fn it_stops_at_the_limit_until_the_user_writes_or_resumes() {
    let mut kinds = vec![user("Go"), agent("Step 0")];
    for step in 0..MAX_STEPS {
        kinds.push(by_auto(&format!("Step {step}")));
        kinds.push(agent(&format!("Step {}", step + 1)));
    }
    let full = chat(&kinds);
    assert_eq!(
        next(&Auto::default(), &full),
        (Stage::Stopped("limit"), None)
    );
    assert!(next(&Auto::new(Some(&full)), &full).1.is_some());
    kinds.extend([user("Go on"), agent("More")]);
    assert_eq!(
        next(&Auto::default(), &chat(&kinds)).1.as_deref(),
        Some("More")
    );
}

#[test]
fn a_step_that_suggests_itself_and_a_stopped_turn_stop_it() {
    let again = chat(&[
        user("Go"),
        agent("Fix it"),
        by_auto("Fix it"),
        agent("Fix it"),
    ]);
    assert_eq!(
        next(&Auto::default(), &again),
        (Stage::Stopped("repeated"), None)
    );
    for (end, why) in [
        (TurnEnd::Cancelled, "cancelled"),
        (TurnEnd::Failed, "failed"),
    ] {
        let stopped = chat(&[user("Go"), agent("More"), turn(end)]);
        assert_eq!(
            next(&Auto::default(), &stopped),
            (Stage::Stopped(why), None)
        );
        assert!(next(&Auto::new(Some(&stopped)), &stopped).1.is_some());
    }
}

#[test]
fn it_says_what_it_works_on_while_the_turn_runs() {
    let mut running = chat(&[user("Go"), agent("Add stops"), by_auto("Add stops")]);
    running.status = Status::Working;
    assert_eq!(
        next(&Auto::default(), &running),
        (
            Stage::Working {
                step: "Add stops".to_owned(),
                count: 1
            },
            None
        )
    );
}

#[test]
fn the_provider_sends_a_step_once_and_shares_where_it_stands() {
    use herdr_chat_protocol::{ClientMessage, read_frame};
    let chats = Chats::default();
    let ((_, writer), (mut server, _)) = crate::connection::pair();
    {
        let mut state = lock(&chats.state);
        let mut live = crate::room::tests::busy(1, 0, Phase::Live);
        live.transcript = Some(chat(&[prompt("Go".to_owned()), agent("Add stops")]));
        live.writer = Some(writer);
        state.chats.push(live);
        state.suggests = true;
    }
    let on = json!({ "auto": true, "chat": "c1" });
    assert!(chats.set_auto(view(None, "other"), "c1", &on).is_err());
    chats.set_auto(view(None, "shell"), "c1", &on).unwrap();
    chats.drive_autos();
    chats.drive_autos();
    let auto = shared(&lock(&chats.state));
    assert_eq!(auto["c1"]["state"], "working");
    assert_eq!(auto["c1"]["step"], "Add stops");
    // Once: the chat's only connection holds one prompt, then ends.
    chats
        .set_auto(
            view(None, "shell"),
            "c1",
            &json!({ "auto": false, "chat": "c1" }),
        )
        .unwrap();
    assert_eq!(shared(&lock(&chats.state)), json!({}));
    lock(&chats.state).chats.clear();
    let Some(ClientMessage::Command {
        command: Command::Prompt { text, .. },
        ..
    }) = read_frame(&mut server).unwrap()
    else {
        panic!("a prompt")
    };
    assert_eq!(told(&text), (Some(Sender::Auto), "Add stops"));
    assert!(
        read_frame::<_, ClientMessage>(&mut server)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_users_prompt_tells_the_agent_only_while_auto_is_on() {
    let mut state = State::default();
    state
        .chats
        .push(crate::room::tests::busy(1, 0, Phase::Live));
    let go = |text: &str| crate::commands::typed(text.to_owned(), Vec::new());
    assert_eq!(mark(&state, "c1", go("Go")).0, go("Go"));
    state.autos.on.insert("c1".to_owned(), Auto::default());
    assert_eq!(mark(&state, "c1", go("/clear")).0, go("/clear"));
    assert_eq!(
        mark(&state, "c1", go("Go")).0,
        go(&tell(Sender::User, "Go"))
    );
}

#[test]
fn a_prompt_of_the_users_takes_the_place_of_what_was_suggested() {
    let mut state = State::default();
    let mut live = crate::room::tests::busy(1, 0, Phase::Live);
    let answered = chat(&[user("Go"), agent("Add stops")]);
    live.transcript = Some(answered.clone());
    state.chats.push(live);
    state.autos.on.insert("c1".to_owned(), Auto::default());
    assert!(next(&state.autos.on["c1"], &answered).1.is_some());
    let own = crate::commands::typed("Something else".to_owned(), Vec::new());
    let (_, entry) = mark(&state, "c1", own);
    // Marking alone changes nothing: the prompt may yet be refused.
    assert!(next(&state.autos.on["c1"], &answered).1.is_some());
    state.autos.answered("c1", entry);
    // The chat does not show their prompt yet.
    assert_eq!(
        next(&state.autos.on["c1"], &answered),
        (Stage::Watching, None)
    );
    // One that never shows does not leave it waiting.
    let late = Instant::now() + START;
    let auto = &state.autos.on["c1"];
    assert_eq!(
        auto.look(&answered, false, late).0,
        Stage::Stopped("unsent")
    );
    let after = chat(&[
        user("Go"),
        agent("Add stops"),
        user("Something else"),
        agent("More"),
    ]);
    assert_eq!(
        next(&state.autos.on["c1"], &after).1.as_deref(),
        Some("More")
    );
}

#[test]
fn the_limit_holds_when_the_chat_drops_its_oldest_entries() {
    let full = chat(&[
        user("Go"),
        agent("Step 0"),
        by_auto("Step 0"),
        agent("Step 1"),
    ]);
    let mut cut = full.clone();
    cut.truncated = true;
    cut.entries.drain(..2);
    let auto = Auto {
        count: MAX_STEPS,
        ..Auto::default()
    };
    assert_eq!(next(&auto, &cut), (Stage::Stopped("limit"), None));
    // The user's own prompt is there: what follows it is all that counts.
    assert_eq!(next(&auto, &full).1.as_deref(), Some("Step 1"));
}

#[test]
fn a_chat_that_failed_or_ended_stops_it() {
    let mut over = chat(&[user("Go"), agent("Add stops"), by_auto("Add stops")]);
    for status in [
        Status::Failed {
            message: "lost".to_owned(),
            restarts: false,
        },
        Status::Exited {
            message: "bye".to_owned(),
            restarts: false,
        },
    ] {
        over.status = status;
        let look = next(&Auto::default(), &over);
        assert_eq!(look, (Stage::Stopped("failed"), None));
    }
}

/// The provider with the chat `c1` of `shell`, live.
pub(crate) fn provider() -> Chats {
    let mut chats = Chats::default();
    chats.starters = crate::Mods::from_settings(
        &Data::map([("starters", Data::List(vec!["shell".into()]))]),
        "starters",
    );
    let live = crate::room::tests::busy(1, 0, Phase::Live);
    lock(&chats.state).chats.push(live);
    chats
}

#[test]
fn any_view_with_a_draft_holds_it_until_the_last_is_empty() {
    let chats = provider();
    let held = || lock(&chats.state).autos.holds("c1");
    let hold = |view: View, held: bool| {
        assert!(chats.heard_hold(view, &json!({ "auto_hold": held, "chat": "c1" })));
    };
    // Before Auto is on, by the view of the same name in two windows.
    hold(view(Some(1), "shell"), true);
    hold(view(Some(2), "shell"), true);
    let on = json!({ "auto": true, "chat": "c1", "held": false });
    chats.set_auto(view(Some(3), "shell"), "c1", &on).unwrap();
    assert!(held());
    hold(view(Some(1), "shell"), false);
    assert!(held());
    // A window closes with its draft; no mod can say so for it.
    let closed = json!({ "closed": true });
    assert!(!chats.heard_hold(view(Some(2), "shell"), &closed));
    assert!(chats.heard_hold(view(Some(2), ""), &closed));
    assert!(!held());
    // Another mod's drafts are of no concern to the chat.
    hold(view(Some(1), "other"), true);
    assert!(!held());
}

#[test]
fn a_prompt_another_mod_may_not_send_leaves_auto_as_it_was() {
    let chats = provider();
    let ready = chat(&[user("Go"), agent("Add stops")]);
    {
        let mut state = lock(&chats.state);
        state.chats[0].transcript = Some(ready.clone());
        state.autos.on.insert("c1".to_owned(), Auto::default());
    }
    let own = || crate::commands::typed("Mine".to_owned(), Vec::new());
    // Not its chat, then a chat with no connection to take it.
    for from in ["other", "shell"] {
        let sent = chats.command(from, "c1", own(), json!(1), "prompt");
        assert!(sent.is_err());
        let state = lock(&chats.state);
        assert!(next(&state.autos.on["c1"], &ready).1.is_some());
    }
}

/// The provider keeping versions, with the chat `c1` of `shell` after a turn
/// not looked at yet, and the program's end of its connection.
pub(crate) fn windowed(
    dir: &std::path::Path,
) -> (
    Chats,
    moonframe_providers::Handle,
    sheprd_client::private_endpoint::Reader,
) {
    std::fs::create_dir_all(dir.join("user/mods")).unwrap();
    let editable = moonframe_providers::Editable {
        layers: vec![("user".to_owned(), dir.join("user"))],
        ..Default::default()
    };
    let (host, _seen) = crate::tests::host("{}", dir);
    let chats = provider();
    let ((_, writer), (server, _)) = crate::connection::pair();
    {
        let mut state = lock(&chats.state);
        let kept = Some(dir.join("kept"));
        state.versions = crate::versions::Versions::restore(kept, Some(&editable), Some(&[]));
        state.chats[0].transcript = Some(chat(&[prompt("Go".to_owned()), agent("Add stops")]));
        state.chats[0].writer = Some(writer);
        state.suggests = true;
    }
    (chats, host, server)
}

#[test]
fn a_step_waits_until_the_window_is_kept_as_the_turn_left_it() {
    let dir = tempfile::tempdir().unwrap();
    let (chats, host, _server) = windowed(dir.path());
    let on = json!({ "auto": true, "chat": "c1" });
    chats.set_auto(view(None, "shell"), "c1", &on).unwrap();
    let working = || shared(&lock(&chats.state))["c1"]["state"] == "working";
    // The turn ended after the versions were last looked at.
    chats.drive_autos();
    assert!(!working());
    crate::versions::watch(&chats.state, &host);
    chats.drive_autos();
    assert!(working());
}
