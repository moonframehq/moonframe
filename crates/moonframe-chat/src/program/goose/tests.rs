use {
    super::*,
    crate::{offers, program, tests::chats},
    serde_json::json,
    std::{fs, os::unix::fs::PermissionsExt, path::Path},
};

fn cli(dir: &Path, help: &str) {
    let program = dir.join("goose");
    fs::write(
        &program,
        format!("#!/bin/sh\n[ \"$*\" = 'acp --help' ] || exit 1\necho '{help}'\n"),
    )
    .unwrap();
    fs::set_permissions(program, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn only_a_local_acp_executable_is_offered_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().as_os_str();
    let mut offers = offers::parse("claude\ngoose");
    let bounds = Bounds {
        deadline: Instant::now() + HELP_TIMEOUT,
        keep: HELP_MAX_BYTES,
        cancelled: &|| false,
    };
    inventory(&mut offers, path, &bounds);
    assert_eq!(offers, offers::parse("claude"));
    cli(dir.path(), "goose migrations");
    inventory(&mut offers, path, &bounds);
    assert_eq!(offers, offers::parse("claude"));
    cli(dir.path(), "Usage: goose.exe acp [OPTIONS]");
    inventory(&mut offers, path, &bounds);
    inventory(&mut offers, path, &bounds);
    assert_eq!(offers, offers::parse("claude\ngoose"));
    assert_eq!(offers::controls(&offers)["goose"]["name"], "Goose");
}

#[test]
fn custom_command_never_uses_builtin_switching_or_a_thread() {
    let dir = tempfile::Builder::new()
        .prefix("agent bin ")
        .tempdir()
        .unwrap();
    let cwd = dir.path();
    cli(cwd, "Usage: goose acp");
    let mut spawn = Spawn {
        program: Path::new("sheprd-acp"),
        fixture: None,
        agent: ID,
        cwd,
        load: None,
        thread_id: Some(herdr_chat_protocol::thread::ThreadId::random()),
        settings: None,
        asks: true,
        path: cwd.as_os_str(),
        log: None,
        mcp_servers: &[],
    };
    let run = |spawn: &Spawn<'_>| {
        let mut cmd = Command::new(spawn.program);
        program::agent_command(&mut cmd, spawn, &|| false)?;
        Ok::<_, String>(cmd)
    };
    let path = cwd.join("goose");
    let custom = ["--name", "Goose", "--", path.to_str().unwrap(), "acp"];
    let fresh = run(&spawn).unwrap();
    assert!(fresh.get_args().eq(custom));
    assert!(
        fresh
            .get_envs()
            .any(|(key, value)| key == "GOOSE_MODE" && value == Some(OsStr::new("approve")))
    );
    spawn.load = Some("saved session");
    let resume = run(&spawn).unwrap();
    assert!(
        resume
            .get_args()
            .eq(["--resume", "saved session"].into_iter().chain(custom))
    );
    fs::remove_file(path).unwrap();
    assert_eq!(run(&spawn).unwrap_err(), MISSING);
}

#[test]
fn missing_or_remote_goose_cannot_start_a_chat() {
    let dir = tempfile::tempdir().unwrap();
    let (app, ..) = chats(dir.path(), r#"{ "starters": ["shell"] }"#);
    assert_eq!(
        app.ask(&json!({"start":ID}), "start").err().unwrap(),
        MISSING
    );
    assert!(
        app.ask(&json!({"start":ID, "host":"other"}), "start")
            .is_err()
    );
}
