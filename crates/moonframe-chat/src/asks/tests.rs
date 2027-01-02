use super::{arguments, refused};

#[test]
fn claude_is_told_the_mode_that_was_picked() {
    let picked = r#"{"agent":"claude","mode":"default"}"#;
    assert_eq!(arguments("claude", Some(picked), false), [
        "--",
        "--permission-mode",
        "default"
    ]);
    let plan = r#"{"agent":"claude","mode":"plan"}"#;
    assert_eq!(arguments("claude", Some(plan), true), [
        "--",
        "--permission-mode",
        "plan"
    ]);
}

#[test]
fn a_provider_that_asks_asks_without_a_pick() {
    let asking = ["--", "--permission-mode", "default"];
    assert_eq!(arguments("claude", None, true), asking);
    let model_only = r#"{"agent":"claude","options":[]}"#;
    assert_eq!(arguments("claude", Some(model_only), true), asking);
}

#[test]
fn nothing_is_said_for_other_agents_or_without_a_mode() {
    let picked = r#"{"agent":"codex","mode":"default"}"#;
    assert!(arguments("codex", Some(picked), true).is_empty());
    assert!(arguments("claude", None, false).is_empty());
    let unknown = r#"{"agent":"claude","mode":"--print"}"#;
    assert!(arguments("claude", Some(unknown), false).is_empty());
    assert_eq!(arguments("claude", Some(unknown), true)[2], "default");
}

#[test]
fn a_chat_is_not_handed_to_a_claude_that_may_not_ask() {
    assert!(refused("claude", true).is_some());
    assert_eq!(refused("claude", false), None);
    assert_eq!(refused("codex", true), None);
}

#[cfg(unix)]
#[test]
fn a_started_program_gets_them_after_the_agent() {
    use {
        crate::program::{Spawn, spawn},
        std::{ffi::OsStr, os::unix::fs::PermissionsExt as _},
    };

    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("chat-peer");
    std::fs::write(&program, "#!/bin/sh\necho \"$@\" >>given\nexit 1\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    for load in [None, Some("session")] {
        let started = spawn(
            &Spawn {
                program: &program,
                fixture: None,
                agent: "claude",
                cwd: dir.path(),
                load,
                thread_id: None,
                settings: None,
                asks: true,
                path: OsStr::new("/usr/bin:/bin"),
                log: None,
                mcp_servers: &[],
            },
            |_| {},
            || false,
        );
        assert!(started.is_err());
    }
    let given = std::fs::read_to_string(dir.path().join("given")).unwrap();
    let ends: Vec<_> = given
        .lines()
        .map(|line| line.split_once("--cwd").unwrap().1)
        .collect();
    assert!(ends[0].ends_with("--choose claude -- --permission-mode default"));
    assert!(ends[1].ends_with("--load session claude -- --permission-mode default"));
}
