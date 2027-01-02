use {super::*, crate::offers};

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn new_chats_start_with_an_installed_agent() {
    assert_eq!(default("claude", &names(&["codex", "claude"])), "claude");
    assert_eq!(default("claude", &names(&["gemini", "pi"])), "gemini");
    assert_eq!(default("claude", &names(&["moltis", "pi"])), "pi");
    assert_eq!(default("claude", &names(&["moltis"])), "moltis");
    // None installed, or not looked for yet.
    assert_eq!(default("claude", &[]), "claude");
    assert_eq!(default("claude", &names(&[recording::AGENT])), "claude");
    let scripted = names(&["codex", recording::AGENT]);
    assert_eq!(default(recording::AGENT, &scripted), recording::AGENT);
}

#[test]
fn a_missing_agent_is_named_with_what_to_do() {
    let gemini = offers::parse(r#"{"agents":[{"agent":"gemini"}]}"#);
    assert_eq!(not_installed("gemini", &gemini), None);
    assert_eq!(
        not_installed("claude", &gemini).unwrap(),
        "Claude is not installed here. Install it, or start a new chat with another agent, \
         such as Gemini."
    );
    assert_eq!(
        not_installed("claude", &[]).unwrap(),
        "Claude is not installed here. Install it and sign in, then start a new chat."
    );
}

#[test]
fn the_program_s_own_words_are_found_among_its_agent_s() {
    let log = "sheprd-acp: first\nsheprd-acp: could not start the agent `npx`\nnode: a warning\n";
    assert_eq!(last_words(log).unwrap(), "could not start the agent `npx`");
    assert_eq!(last_words("node: a warning\n"), None);
    assert_eq!(last_words("sheprd-acp: \n"), None);
    let long = format!("herdr-acp: {}", "é".repeat(WORDS + 9));
    assert_eq!(last_words(&long).unwrap().chars().count(), WORDS);
}

#[test]
fn only_the_end_of_a_long_log_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("chat.log");
    let noise = "agent: é noise\n".repeat(20_000);
    std::fs::write(&log, format!("{noise}sheprd-acp: sign in first\n")).unwrap();
    let end = tail(&log).unwrap();
    assert!(end.len() < noise.len() / 2);
    assert_eq!(last_words(&end).unwrap(), "sign in first");
    std::fs::write(&log, "sheprd-acp: short\n").unwrap();
    assert_eq!(last_words(&tail(&log).unwrap()).unwrap(), "short");
}

/// The whole way: a chat with an agent that is not installed says so, one
/// that is but does not start says why, and new chats use the one there is.
#[cfg(unix)]
#[test]
fn a_chat_that_cannot_start_says_why() {
    use {
        crate::Chats,
        moonframe_providers::Native as _,
        serde_json::{Value, json},
        std::{
            os::unix::fs::PermissionsExt as _,
            time::{Duration, Instant},
        },
    };

    let dir = tempfile::tempdir().unwrap();
    let peer = dir.path().join("chat-peer");
    let script = "#!/bin/sh\ncase \"$1\" in\n agents) echo '{\"agents\":[{\"agent\":\"gemini\"}]}' ;;\n *) echo 'sheprd-acp: sign in first' >&2; exit 1 ;;\nesac\n";
    std::fs::write(&peer, script).unwrap();
    std::fs::set_permissions(&peer, std::fs::Permissions::from_mode(0o755)).unwrap();
    let options = json!({ "starters": ["chat"], "program": peer, "cwd": dir.path(),
        "store": dir.path().join("store.json") });
    let (host, seen) = crate::tests::host(&options.to_string(), dir.path());
    let mut chats = Chats::default();
    chats.isolated = true;
    chats.start(&host).unwrap();
    let until = |chats: &mut Chats, done: &dyn Fn(&Value) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            chats.tick(&host);
            let published = crate::tests::published(&seen);
            if done(&published) {
                return published;
            }
            assert!(Instant::now() < deadline, "{published}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    until(&mut chats, &|published| published["default"] == "gemini");
    let start = |chats: &mut Chats, agent: &str| {
        let message = moonframe_providers::from_json(&json!({ "start": agent })).unwrap();
        chats.receive(&host, "chat", message);
        let failed = |published: &Value| published["chats"][0]["status"] == "failed";
        until(chats, &failed)["chats"][0].clone()
    };
    let missing = start(&mut chats, "claude");
    let error = missing["error"].as_str().unwrap();
    assert!(
        error.starts_with("Claude is not installed here."),
        "{error}"
    );
    // The default, now the agent that is installed.
    let there = start(&mut chats, "");
    assert_eq!(there["agent"], "gemini");
    assert_eq!(there["error"], "sign in first");
}
