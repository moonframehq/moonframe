use {
    crate::{
        Chat, Chats, lock,
        tests::{Seen, chats, published},
    },
    moonframe_providers::{Handle, Native as _},
    std::{
        fs,
        os::unix::fs::PermissionsExt as _,
        path::Path,
        thread,
        time::{Duration, Instant},
    },
};

/// An app whose chat program lists Claude, Codex and Pi.
fn app(dir: &Path, agent: &str) -> (Chats, Handle, Seen) {
    let program = dir.join("sheprd-acp");
    let agents = r#"{"agents":[{"agent":"claude"},{"agent":"codex"},{"agent":"pi"}]}"#;
    fs::write(&program, format!("#!/bin/sh\necho '{agents}'\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let program = program.display();
    chats(
        dir,
        &format!(r#"{{ "store": "STORE", "program": "{program}", "agent": "{agent}" }}"#),
    )
}

/// `app.chat.default`, once the agents are known.
fn default(chats: &mut Chats, host: &Handle, seen: &Seen) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        chats.tick(host);
        let shared = published(seen);
        if !shared["agents"].as_array().unwrap().is_empty() {
            return shared["default"].as_str().unwrap().to_owned();
        }
        assert!(Instant::now() < deadline, "{shared:#}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Looks again as if at the first launch, `used` being the agents used.
fn look(chats: &mut Chats, host: &Handle, used: fn() -> Vec<&'static str>) {
    {
        let mut state = lock(&chats.state);
        state.recent.on = true;
        state.recent.used = used;
        state.agents.clear();
    }
    chats.look_for_agents(host);
}

#[test]
fn the_first_chat_starts_with_the_agent_used_last_and_so_do_the_next_launches() {
    let dir = tempfile::tempdir().unwrap();
    // Started with a name, so it reads nothing of this computer's.
    let (mut first, host, seen) = app(dir.path(), "claude");
    assert_eq!(default(&mut first, &host, &seen), "claude");
    // The one used last is not installed.
    look(&mut first, &host, || vec!["gemini", "codex", "claude"]);
    assert_eq!(default(&mut first, &host, &seen), "codex");
    // It is kept, whatever is used since.
    look(&mut first, &host, || vec!["pi"]);
    assert_eq!(default(&mut first, &host, &seen), "codex");
    drop(first);

    let (mut again, host, seen) = app(dir.path(), "recent");
    assert_eq!(default(&mut again, &host, &seen), "codex");
    lock(&again.state).agents.retain(|agent| agent != "codex");
    assert_eq!(lock(&again.state).default_agent("claude"), "claude");
    drop(again);

    // An agent the user set in the provider's settings comes first.
    let (mut set, host, seen) = app(dir.path(), "pi");
    assert_eq!(default(&mut set, &host, &seen), "pi");
}

#[test]
fn an_app_with_chats_or_no_agent_used_keeps_its_own_default() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = app(dir.path(), "claude");
    default(&mut chats, &host, &seen);
    look(&mut chats, &host, Vec::new);
    assert_eq!(default(&mut chats, &host, &seen), "claude");
    let chat = Chat::starting("c1".into(), "shell".into(), "claude".into(), "/".into());
    lock(&chats.state).chats.push(chat);
    look(&mut chats, &host, || vec!["codex"]);
    assert_eq!(default(&mut chats, &host, &seen), "claude");
}
