use {
    super::*,
    crate::{auto::tests::windowed, commands, lock, offers},
    herdr_chat_protocol::{ClientMessage, PermissionId, read_frame},
};

#[test]
fn loss_of_local_support_hides_controls_without_discarding_history() {
    let mut chat = json!({
        "agent":"moltis","status":"live","session":"saved","error":null,
        "waiting":true,"asks":"permission","needs_model":true,
        "view":{"rows":[{"text":"history"}],"agents":[{"id":"moltis"},{"id":"codex"}],
        "permissions":[{"id":4}],"model":{"current":"selected"},"settings":[{"id":"tools"}]}
    });
    let mut remote = chat.clone();
    remote["host"] = json!({"id":"remote"});
    let saved = remote.clone();
    restrict(&mut remote, false);
    assert_eq!(remote, saved);
    let mut external = chat.clone();
    external["agent"] = json!("codex");
    restrict(&mut external, false);
    assert_eq!(external["view"]["agents"], json!([{"id":"codex"}]));
    assert_eq!(external["view"]["permissions"][0]["id"], 4);
    restrict(&mut chat, false);
    assert_eq!(chat["unavailable"], UNAVAILABLE);
    assert_eq!(chat["session"], "saved");
    assert_eq!(chat["view"]["rows"][0]["text"], "history");
    assert!(chat["view"]["model"].is_null() && chat["asks"].is_null());
    assert_eq!(chat["view"]["permissions"], json!([]));
    assert_eq!(chat["view"]["settings"], json!([]));
}

#[test]
fn stale_sends_and_answers_never_cross_a_rollback_or_replay_on_restore() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, mut peer) = windowed(dir.path());
    {
        let mut state = lock(&chats.state);
        state.chats[0].agent = "moltis".into();
        state.chats[0].session = Some("saved".into());
        state.agents = vec!["moltis".into(), "codex".into()];
    }
    let prompt = || commands::typed("unsent".into(), Vec::new());
    let answer = || Command::Answer {
        permission: PermissionId(1),
        option: "once".into(),
    };
    chats
        .command("shell", "c1", prompt(), json!("held"), "prompt")
        .unwrap();
    {
        let mut state = lock(&chats.state);
        assert!(!state.chats[0].held.is_empty());
        state.agents = vec!["codex".into()];
        state.update_moltis_access(&host);
        assert!(state.chats[0].held.is_empty() && state.pending.is_empty());
        assert!(state.chats[0].writer.as_ref().unwrap().moltis_paused);
    }
    for (cmd, action) in [(prompt(), "prompt"), (answer(), "answer")] {
        assert_eq!(
            chats
                .command("shell", "c1", cmd, json!("stale"), action)
                .unwrap_err(),
            UNAVAILABLE
        );
    }
    assert!(offers::settings(&json!({"load":"saved"}), "moltis", &[]).is_err());
    assert!(chats.ask(&json!({"warm":"moltis"}), "warm").is_err());
    assert_eq!(chats.resume(&host, "shell", "c1").unwrap_err(), UNAVAILABLE);
    chats
        .command("shell", "c1", Command::Cancel, json!("stop"), "cancel")
        .unwrap();
    assert!(matches!(
        read_frame::<_, ClientMessage>(&mut peer).unwrap(),
        Some(ClientMessage::Command {
            command: Command::Cancel,
            ..
        })
    ));
    {
        let mut state = lock(&chats.state);
        state.agents.push("moltis".into());
        state.update_moltis_access(&host);
        state.chats[0].phase = Phase::Reconnecting;
        assert!(state.check_moltis_command("c1", &answer()).is_err());
        state.chats[0].phase = Phase::Live;
        assert!(!state.chats[0].writer.as_ref().unwrap().moltis_paused);
    }
    crate::versions::watch(&chats.state, &host);
    chats.send_held(&host);
    chats
        .command(
            "shell",
            "c1",
            commands::typed("explicit".into(), Vec::new()),
            json!("restore"),
            "prompt",
        )
        .unwrap();
    let next = read_frame::<_, ClientMessage>(&mut peer).unwrap();
    assert!(
        matches!(next, Some(ClientMessage::Command { command: Command::Prompt { text, .. }, .. }) if text == "explicit")
    );
}

#[test]
fn a_queued_handoff_cannot_redirect_following_text_to_the_previous_agent() {
    let dir = tempfile::tempdir().unwrap();
    let (chats, host, _peer) = windowed(dir.path());
    lock(&chats.state).agents = vec!["codex".into(), "moltis".into()];
    let switch = || commands::command("agent", &json!({"agent":"moltis"}), None).unwrap();
    for command in [
        commands::typed("original".into(), vec![]),
        switch(),
        commands::typed("private".into(), vec![]),
    ] {
        chats
            .command("shell", "c1", command, json!("queued"), "send")
            .unwrap();
    }
    let mut state = lock(&chats.state);
    state.agents = vec!["codex".into()];
    state.update_moltis_access(&host);
    let kept = &state.chats[0].held;
    assert!(matches!(kept.as_slice(), [(_,Command::Prompt{text,..})] if text=="original"));
    assert!(state.check_moltis_command("c1", &switch()).is_err());
    assert!(
        state
            .check_moltis_command("c1", &commands::typed("for codex".into(), vec![]))
            .is_ok()
    );
}

/// Set MOONFRAME_TEST_ROLLBACK_HELPER to repeat the inventory transitions
/// with an actual switchable binary. The default fixture is entirely local.
#[cfg(unix)]
#[test]
fn refreshing_the_helper_rechecks_capabilities_on_the_same_live_connection() {
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        thread,
        time::{Duration, Instant},
    };
    moonframe_providers::set_profile("simple");
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, _peer) = windowed(dir.path());
    let script = dir.path().join("sheprd-acp");
    let disabled = dir.path().join("disabled");
    for (name, content) in [
        (
            &script,
            r#"#!/bin/sh
set -eu
test "$1" = agents
root=${0%/*}
off=
if [ -f "$root/disabled" ]; then off=1; fi
if [ -n "${MOONFRAME_TEST_ROLLBACK_HELPER:-}" ]; then
    exec /usr/bin/env -i PATH="$root" HOME="$root" XDG_CONFIG_HOME="$root/config" XDG_STATE_HOME="$root/state" SHEPRD_PROVIDER_PROFILE=simple ${off:+SHEPRD_DISABLE_MOLTIS=1} "$MOONFRAME_TEST_ROLLBACK_HELPER" "$@"
fi
if [ -n "$off" ]; then echo '{"agents":[{"agent":"codex"}]}'
else echo '{"agents":[{"agent":"codex"},{"agent":"moltis"}]}'; fi
"#,
        ),
        (&dir.path().join("codex"), "#!/bin/sh\nexit 1\n"),
    ] {
        fs::write(name, content).unwrap();
        fs::set_permissions(name, fs::Permissions::from_mode(0o700)).unwrap();
    }
    chats.program = Some(script);
    lock(&chats.state).chats[0].agent = "moltis".into();
    let refresh = |enabled: bool| {
        chats.look_for_agents(&host);
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let state = lock(&chats.state);
            if state.setup.shared()["looking"] == false {
                assert_eq!(state.setup.shared()["looked"], "ready");
                assert_eq!(state.moltis_available(), enabled);
                assert_eq!(
                    state.chats[0].writer.as_ref().unwrap().moltis_paused,
                    !enabled
                );
                assert!(state.agents.iter().any(|name| name == "codex"));
                break;
            }
            drop(state);
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
    };
    refresh(true);
    fs::write(&disabled, "1").unwrap();
    refresh(false);
    fs::remove_file(&disabled).unwrap();
    refresh(true);
}
