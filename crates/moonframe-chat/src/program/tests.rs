use crate::program::{MCP_OPTION, NO_GATEWAY_OPTION, help_names};
#[cfg(unix)]
use {
    crate::program::{Takes, list_agents, takes, takes_within},
    std::{
        ffi::OsStr,
        os::unix::fs::PermissionsExt,
        time::{Duration, Instant},
    },
};

#[test]
fn only_a_help_listing_the_option_takes_mcp_servers() {
    let newer = "Options:\n  --name NAME    The name to show\n  --mcp-server JSON\n                 Also give the agent this stdio MCP server\n";
    let older = "Options:\n  --name NAME    The name to show\n  --brief-file FILE\n";
    // Named only in prose, it is not an option.
    let prose = "Options:\n  --mcp-config   Passes --mcp-server values on\n";
    assert!(help_names(newer, MCP_OPTION));
    assert!(!help_names(older, MCP_OPTION));
    assert!(!help_names(prose, MCP_OPTION));
    assert!(!help_names(newer, NO_GATEWAY_OPTION));
}

#[cfg(unix)]
#[test]
fn the_program_s_own_help_says_whether_it_takes_mcp_servers() {
    let dir = tempfile::tempdir().unwrap();
    let script = |name: &str, body: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let path = OsStr::new("/usr/bin:/bin");
    let newer = script("newer", "printf 'Options:\\n  --mcp-server JSON\\n'");
    let older = script("older", "printf 'Options:\\n  --name NAME\\n'");
    let failing = script("failing", "printf '  --mcp-server JSON\\n'; exit 2");
    assert!(takes(&newer, path).mcp_servers);
    assert!(!takes(&newer, path).no_gateway);
    let newest = script(
        "newest",
        "printf 'Options:\\n  --mcp-server JSON\\n  --no-gateway   Leave out\\n'",
    );
    assert_eq!(takes(&newest, path), Takes {
        mcp_servers: true,
        no_gateway: true,
    });
    assert!(!takes(&older, path).mcp_servers);
    assert!(!takes(&failing, path).mcp_servers);
    assert!(!takes(&dir.path().join("missing"), path).mcp_servers);
}

/// It would have the servers set up in Sheprd without a word of it.
#[cfg(unix)]
#[test]
fn a_program_that_did_not_answer_is_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("busy");
    let script = "#!/bin/sh\n[ -f \"$0.asked\" ] || { : >\"$0.asked\"; exit 1; }\n\
                  printf 'Options:\\n  --no-gateway   Leave out\\n'\n";
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(takes(&program, OsStr::new("/usr/bin:/bin")).no_gateway);
}

#[cfg(unix)]
#[test]
fn help_check_uses_the_provided_path() {
    use std::{ffi::OsString, os::unix::fs::symlink};
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    // The shell does not retry ETXTBSY if a concurrent fork inherited a
    // writer to the helper. Give an existing executable a PATH-only name.
    symlink("/bin/sh", bin.join("custom-help-helper")).unwrap();
    let wrapper = dir.path().join("wrapper");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\ncustom-help-helper -c 'echo --mcp-server JSON'\n",
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let base_path = OsStr::new("/usr/bin:/bin");
    assert!(!takes(&wrapper, base_path).mcp_servers);

    let mut expanded = OsString::from(bin.as_os_str());
    expanded.push(":/usr/bin:/bin");
    assert!(takes(&wrapper, &expanded).mcp_servers);
}

#[cfg(unix)]
#[test]
fn help_check_bounds_a_stalling_program_and_reaps_it() {
    use rustix::process::{Pid, test_kill_process};
    let dir = tempfile::tempdir().unwrap();
    let stalling = dir.path().join("stalling");
    let pid_file = dir.path().join("stalling.pid");
    std::fs::write(
        &stalling,
        "#!/bin/sh\nprintf '%d\\n' \"$$\" > \"$0.pid\"\nsleep 60\n",
    )
    .unwrap();
    std::fs::set_permissions(&stalling, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Long enough for a busy machine to start the shell, which writes its pid.
    let started = Instant::now();
    let result = takes_within(
        &stalling,
        OsStr::new("/usr/bin:/bin"),
        Duration::from_secs(2),
    );
    assert_eq!(result, None);
    assert!(started.elapsed() < Duration::from_secs(20));

    let raw: i32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let pid = Pid::from_raw(raw).unwrap();
    assert!(test_kill_process(pid).is_err());
}

#[cfg(unix)]
#[test]
fn a_stalling_list_of_agents_is_given_up_when_late_or_no_longer_wanted() {
    let dir = tempfile::tempdir().unwrap();
    let stalling = dir.path().join("stalling");
    std::fs::write(&stalling, "#!/bin/sh\nsleep 60\n").unwrap();
    std::fs::set_permissions(&stalling, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = OsStr::new("/usr/bin:/bin");

    let started = Instant::now();
    let late = list_agents(&stalling, path, Duration::from_millis(300), &|| false);
    assert!(late.is_none());
    // Closed once it runs: long before it would be late.
    let closed = || started.elapsed() > Duration::from_millis(600);
    assert!(list_agents(&stalling, path, Duration::from_secs(50), &closed).is_none());
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[cfg(unix)]
#[test]
fn what_an_ended_program_left_running_is_killed_when_late() {
    use rustix::process::{Pid, test_kill_process};
    let dir = tempfile::tempdir().unwrap();
    for (name, exit) in [("done", 0), ("failed", 1)] {
        let leaving = dir.path().join(name);
        let script = format!("#!/bin/sh\nsleep 60 &\necho $! > \"$0.pid\"\nexit {exit}\n");
        std::fs::write(&leaving, script).unwrap();
        std::fs::set_permissions(&leaving, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Long enough for a busy machine to start the shell.
        let path = OsStr::new("/usr/bin:/bin");
        assert!(list_agents(&leaving, path, Duration::from_secs(2), &|| false).is_none());
        let pid = std::fs::read_to_string(leaving.with_extension("pid")).unwrap();
        let pid = Pid::from_raw(pid.trim().parse().unwrap()).unwrap();
        // Its new parent reaps it soon.
        let deadline = Instant::now() + Duration::from_secs(10);
        while test_kill_process(pid).is_ok() {
            assert!(Instant::now() < deadline, "{name} left it running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
