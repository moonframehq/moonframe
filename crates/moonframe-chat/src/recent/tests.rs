use {
    super::{DefaultAgent, Recent},
    crate::{
        Chat, Chats, lock,
        tests::{Seen, host, published},
    },
    herdr_chat_protocol::Agent,
    moonframe_providers::{Handle, Native as _},
    serde_json::json,
    std::{
        fs,
        os::unix::fs::PermissionsExt as _,
        path::Path,
        thread,
        time::{Duration, Instant},
    },
};

type Used = fn() -> Vec<Agent>;

/// For a launch that has no reason to look for the agents used.
const NOT_ASKED: Used = || panic!("it looked for the agents used");

/// Launches an app whose settings have `agent` and whose chat program lists
/// `installed`, on a computer where `used` were.
fn launch(dir: &Path, agent: &str, installed: &[&str], used: Used) -> (Chats, Handle, Seen) {
    let program = dir.join("sheprd-acp");
    let listed: Vec<_> = installed
        .iter()
        .map(|one| json!({ "agent": one }))
        .collect();
    let listed = json!({ "agents": listed });
    // It answers once `default` asks, so what is shared before that is seen.
    let go = dir.join("go");
    let _ = fs::remove_file(&go);
    let wait = format!("until [ -e '{}' ]; do sleep 0.01; done", go.display());
    fs::write(&program, format!("#!/bin/sh\n{wait}\necho '{listed}'\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let settings = json!({ "store": dir.join("chats.json"), "program": program, "agent": agent });
    let (host, seen) = host(&settings.to_string(), dir);
    let mut chats = Chats::default();
    chats.isolated = true;
    lock(&chats.state).setup.tools.used = used;
    chats.start(&host).unwrap();
    (chats, host, seen)
}

/// `app.chat.default`, once the look for agents ended.
fn default((chats, host, seen): &mut (Chats, Handle, Seen)) -> String {
    let program = chats.program.as_ref().unwrap();
    fs::write(program.with_file_name("go"), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        chats.tick(host);
        let shared = published(seen);
        if shared["setup"]["looking"] == false {
            assert_eq!(shared["deciding"], false);
            return shared["default"].as_str().unwrap().to_owned();
        }
        assert!(Instant::now() < deadline, "{shared:#}");
        thread::sleep(Duration::from_millis(10));
    }
}

const ALL: &[&str] = &["claude", "codex", "pi"];

#[test]
fn a_recent_lumen_choice_survives_a_helper_downgrade() {
    // The provider profile is write-once for the process. Run this fixture
    // alone so neither its outcome nor other tests depend on execution order.
    const CHILD: &str = "MOONFRAME_TEST_RECENT_LUMEN";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recent::tests::a_recent_lumen_choice_survives_a_helper_downgrade",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    moonframe_providers::set_profile("simple");
    let dir = tempfile::tempdir().unwrap();
    let mut first = launch(dir.path(), "recent", &["codex", "lumen"], || {
        vec![Agent::Moltis]
    });
    assert_eq!(default(&mut first), "moltis");
    drop(first);
    let mut older = launch(dir.path(), "recent", &["codex", "moltis"], NOT_ASKED);
    assert_eq!(default(&mut older), "moltis");
}

#[test]
fn a_first_run_starts_with_the_agent_used_last_and_so_do_the_next_launches() {
    let dir = tempfile::tempdir().unwrap();
    // The one used last is not installed.
    let used: Used = || vec![Agent::Gemini, Agent::Codex, Agent::Claude];
    let mut first = launch(dir.path(), "recent", ALL, used);
    // Nothing is to be sent to an agent before it is known which.
    assert_eq!(published(&first.2)["deciding"], true);
    assert_eq!(default(&mut first), "codex");
    drop(first);

    // It is kept, whatever is used since.
    let mut again = launch(dir.path(), "recent", ALL, NOT_ASKED);
    assert_eq!(published(&again.2)["default"], "codex");
    assert_eq!(default(&mut again), "codex");
    assert_eq!(published(&again.2)["deciding"], false);
    drop(again);

    // It was uninstalled since: nothing is to be sent to it meanwhile.
    let mut gone = launch(dir.path(), "recent", &["claude", "pi"], NOT_ASKED);
    assert_eq!(published(&gone.2)["deciding"], true);
    assert_eq!(default(&mut gone), "claude");
    assert_eq!(published(&gone.2)["deciding"], false);
}

#[test]
fn an_agent_set_by_name_is_not_looked_for() {
    let dir = tempfile::tempdir().unwrap();
    let mut set = launch(dir.path(), "pi", ALL, NOT_ASKED);
    assert_eq!(default(&mut set), "pi");
    drop(set);
    // Nor is one that is not installed any more sent to.
    let mut gone = launch(dir.path(), "pi", &["codex"], NOT_ASKED);
    assert_eq!(published(&gone.2)["deciding"], true);
    assert_eq!(default(&mut gone), "codex");
}

#[test]
fn the_agent_the_user_picked_comes_first() {
    let dir = tempfile::tempdir().unwrap();
    let saved = json!({ "preferred_agent": "pi" });
    fs::write(dir.path().join("chats.json"), saved.to_string()).unwrap();
    let mut app = launch(dir.path(), "recent", ALL, NOT_ASKED);
    // It is told only once it is known to be installed.
    assert_eq!(published(&app.2)["deciding"], true);
    assert_eq!(default(&mut app), "claude");
    assert_eq!(published(&app.2)["preferred_agent"], "pi");
}

#[test]
fn an_app_with_chats_keeps_its_default() {
    let dir = tempfile::tempdir().unwrap();
    let chat =
        json!({ "id": "c1", "owner": "shell", "agent": "claude", "cwd": "/", "ended": true });
    let saved = json!({ "chats": [chat] });
    fs::write(dir.path().join("chats.json"), saved.to_string()).unwrap();
    let mut app = launch(dir.path(), "recent", ALL, NOT_ASKED);
    assert_eq!(default(&mut app), "claude");
}

#[test]
fn the_agents_used_are_looked_for_once_and_matched_as_one_is_installed() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = launch(dir.path(), "recent", &["claude"], || vec![Agent::Codex]);
    assert_eq!(default(&mut app), "claude");
    let mut state = lock(&app.0.state);
    assert!(!state.wants_used());
    let installed = ["claude".to_owned(), "codex".to_owned()];
    // Not once there is a chat.
    let chat = Chat::starting("c1".into(), "shell".into(), "claude".into(), "/".into());
    state.chats.push(chat);
    assert!(!state.settle_default(None, &installed));
    state.chats.clear();
    assert!(state.settle_default(None, &installed));
    assert!(matches!(
        state.default_agent,
        DefaultAgent::Recent(Recent::Kept(Agent::Codex))
    ));
}

#[test]
fn a_look_that_fails_holds_nothing_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = launch(dir.path(), "recent", ALL, Vec::new);
    default(&mut app);
    let mut state = lock(&app.0.state);
    state.default_agent = DefaultAgent::Recent(Recent::Unknown);
    // Another look runs, after one that ended.
    state.setup.look();
    assert!(state.wants_used() && !state.deciding());
}
