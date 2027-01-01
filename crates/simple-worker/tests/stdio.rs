#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    process::{Child, ChildStdout, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use {
    moonkit_exec::{SYSTEM_EXEC_COMMAND, SystemExecReply},
    rustix::process::{Pid, Signal, kill_process},
    serde_json::{Value, json},
    tempfile::TempDir,
};

const LINE: usize = 1_048_576;

struct Home {
    dir: TempDir,
    root: PathBuf,
    path: PathBuf,
    config: Value,
}

impl Home {
    fn new(script: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("sub")).unwrap();
        let path = dir.path().join(".config/simple/worker.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let program = dir.path().join("test tool");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let config = json!({
            "id":"Box_1-a","root":root,"maxTimeoutMs":5000,
            "commands":[{"name":"test","program":program,"args":[],"allowUnattended":true}]
        });
        Self {
            dir,
            root,
            path,
            config,
        }
    }

    fn worker(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_simple-worker"));
        cmd.arg("serve")
            .env_clear()
            .env("HOME", self.dir.path())
            .env("PRIVATE_VALUE", "do not inherit")
            .current_dir(self.dir.path());
        cmd
    }

    fn start(&self) -> Connection {
        fs::write(&self.path, self.config.to_string()).unwrap();
        Connection::open(self.worker())
    }

    fn run(&self, request: Value) -> SystemExecReply {
        let mut conn = self.start();
        conn.send(request);
        conn.finish()
    }
}

struct Connection {
    child: Child,
    out: BufReader<ChildStdout>,
}

impl Connection {
    fn open(mut worker: Command) -> Self {
        let mut child = worker
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut conn = Self { child, out };
        let hello: Value = serde_json::from_str(&conn.line()).unwrap();
        assert_eq!(
            hello,
            json!({"version":1,"id":"Box_1-a","operations":["system.exec.v1"]})
        );
        conn
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        assert!(line.ends_with('\n') && line.len() <= LINE);
        line
    }

    fn write(&mut self, bytes: &[u8]) {
        self.child.stdin.as_mut().unwrap().write_all(bytes).unwrap();
    }

    fn send(&mut self, request: Value) {
        self.write(
            format!("{}\n", json!({"op":SYSTEM_EXEC_COMMAND, "request":request})).as_bytes(),
        );
    }

    fn finish(mut self) -> SystemExecReply {
        let reply = serde_json::from_str(&self.line()).unwrap();
        assert_eq!(self.out.read(&mut [0]).unwrap(), 0);
        assert!(self.child.wait().unwrap().success());
        reply
    }
}

fn request() -> Value {
    json!({"program":"test","timeoutMs":4000})
}

fn denied(reply: SystemExecReply) {
    assert!(matches!(reply, SystemExecReply::Error { .. }), "{reply:?}");
}

#[test]
fn default_home_exact_argv_environment_cwd_and_null_stdin() {
    let mut home = Home::new(
        r#"
        if read -r line; then exit 9; fi
        printf '%s\n' "$#" "$1" "$2" "$3" "$TERM" "${PRIVATE_VALUE-unset}" "${HOME-unset}"
        /bin/cat here
        printf 'warning' >&2
        exit 7"#,
    );
    fs::write(home.root.join("sub/here"), "inside").unwrap();
    let args = json!(["a b", "", "$(touch injected); *"]);
    home.config["commands"][0]["args"] = args.clone();
    let reply = home.run(json!({
        "program":"test", "args":args, "cwd":"sub", "env":{"TERM":"literal"}, "timeoutMs":4000
    }));
    assert_eq!(reply, SystemExecReply::Completed {
        stdout: "3\na b\n\n$(touch injected); *\nliteral\nunset\nunset\ninside".into(),
        stderr: "warning".into(),
        exit_code: 7
    });
    assert!(!home.root.join("sub/injected").exists());
}

#[test]
fn absolute_config_overrides_an_independent_empty_home() {
    let home = Home::new("printf explicit");
    let other = Home::new("exit 99");
    fs::write(&home.path, home.config.to_string()).unwrap();
    let mut cmd = other.worker();
    cmd.arg("--config").arg(&home.path);
    let mut conn = Connection::open(cmd);
    conn.send(request());
    assert_eq!(conn.finish(), SystemExecReply::Completed {
        stdout: "explicit".into(),
        stderr: String::new(),
        exit_code: 0
    });
}

fn fails_before_hello(cmd: &mut Command) {
    let output = cmd.output().unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(!output.stderr.is_empty());
}

#[test]
fn invalid_configuration_fails_before_hello() {
    let home = Home::new("exit 0");
    fails_before_hello(&mut home.worker());
    fs::write(&home.path, home.config.to_string()).unwrap();
    fails_before_hello(
        home.worker()
            .args(["--config", ".config/simple/worker.json"]),
    );
    fails_before_hello(home.worker().env("HOME", "."));
    fails_before_hello(home.worker().arg("--target"));
    for (pointer, bad) in [
        ("/id", json!("")),
        ("/id", json!("-bad")),
        ("/id", json!("a b")),
        ("/id", json!("é")),
        ("/id", json!("a".repeat(65))),
        ("/root", json!("project")),
        ("/root", json!(home.path)),
        ("/root", json!(home.root.join("../project"))),
        ("/maxTimeoutMs", json!(0)),
        ("/maxTimeoutMs", json!(300001)),
        ("/commands/0/program", json!("test")),
        ("/commands/0/program", json!(home.root)),
        ("/commands/0/program", json!(home.path)),
        ("/commands/0/name", json!("/bin/sh")),
        ("/commands/0/allowUnattended", json!("true")),
        ("/commands/0/args", json!(["\0"])),
    ] {
        let mut config = home.config.clone();
        *config.pointer_mut(pointer).unwrap() = bad;
        fs::write(&home.path, config.to_string()).unwrap();
        fails_before_hello(&mut home.worker());
    }
    let mut config = home.config.clone();
    config["commands"][0]
        .as_object_mut()
        .unwrap()
        .remove("args");
    fs::write(&home.path, config.to_string()).unwrap();
    fails_before_hello(&mut home.worker());
    config = home.config.clone();
    config["allowAll"] = json!(true);
    fs::write(&home.path, config.to_string()).unwrap();
    fails_before_hello(&mut home.worker());
}

#[test]
fn unattended_access_is_explicit_and_scoped_to_one_invocation() {
    let mut home = Home::new("echo ran >> ran");
    let mut disabled = home.config["commands"][0].clone();
    disabled.as_object_mut().unwrap().remove("allowUnattended");
    home.config["commands"][0]["args"] = json!(["approved"]);
    home.config["commands"]
        .as_array_mut()
        .unwrap()
        .push(disabled);
    denied(home.run(request()));
    denied(home.run(json!({"program":"test","timeoutMs":4000,"allowUnattended":true})));
    home.config["commands"][1]["allowUnattended"] = json!(false);
    denied(home.run(request()));
    assert!(!home.root.join("ran").exists());

    let approved = json!({"program":"test","timeoutMs":4000,"args":["approved"]});
    for _ in 0..2 {
        assert!(matches!(
            home.run(approved.clone()),
            SystemExecReply::Completed { exit_code: 0, .. }
        ));
    }
    assert_eq!(
        fs::read_to_string(home.root.join("ran")).unwrap(),
        "ran\nran\n"
    );

    // Conflicting grants for the same invocation cannot depend on file order.
    home.config["commands"][1]["args"] = json!(["approved"]);
    fs::write(&home.path, home.config.to_string()).unwrap();
    fails_before_hello(&mut home.worker());
}

#[test]
fn denials_do_not_execute() {
    let mut home = Home::new("echo ran > ran");
    symlink(home.dir.path(), home.root.join("escape")).unwrap();
    symlink(&home.root, home.root.join("sub/link")).unwrap();
    for change in [
        json!({"program":"Test"}),
        json!({"program":home.config["commands"][0]["program"]}),
        json!({"args":["--verbose"]}),
        json!({"args":["\0"]}),
        json!({"cwd":home.root}),
        json!({"cwd":"sub/.."}),
        json!({"cwd":"../project"}),
        json!({"cwd":"escape"}),
        json!({"cwd":"escape/project"}),
        json!({"cwd":"sub/link"}),
        json!({"cwd":"missing"}),
        json!({"cwd":""}),
        json!({"cwd":"\0"}),
        json!({"timeoutMs":0}),
        json!({"timeoutMs":300001}),
        json!({"unknown":true}),
        json!({"env":{"PATH":"."}}),
        json!({"env":{"TERM":"x","LD_PRELOAD":"x"}}),
        json!({"env":{"LC_BAD-KEY":"x"}}),
        json!({"env":{"TERM":"\0"}}),
    ] {
        let mut req = request();
        req.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        denied(home.run(req));
    }
    denied(home.run(json!({"program":"test"})));
    home.config["commands"][0]["args"] = json!(["--verbose"]);
    denied(home.run(request()));
    home.config["commands"] = json!([]);
    denied(home.run(request()));
    assert!(!home.root.join("ran").exists());
    assert!(!home.dir.path().join("ran").exists());
}

#[test]
fn strict_framing_and_inclusive_wire_limit() {
    let home = Home::new("printf ok");
    for bytes in [
        &b"{\xff}\n"[..], b"{}\n", b"{}\n{}\n",
        b"[\"system.exec.v1\",{\"program\":\"test\",\"timeoutMs\":1000}]\n",
        b"{\"op\":\"system.exec.v1\",\"request\":[\"test\",[],null,{},1000]}\n",
        b"{\"op\":\"system.exec.v1\",\"request\":{\"program\":\"bad\",\"program\":\"test\",\"timeoutMs\":1000}}\n",
        b"{\"op\":\"other\",\"request\":{\"program\":\"test\",\"timeoutMs\":1000}}\n",
        b"{\"op\":\"system.exec.v1\",\"id\":\"box\",\"request\":{\"program\":\"test\",\"timeoutMs\":1000}}\n",
    ] {
        let mut conn = home.start();
        conn.write(bytes);
        denied(conn.finish());
    }
    let mut bytes =
        serde_json::to_vec(&json!({"op":SYSTEM_EXEC_COMMAND,"request":request()})).unwrap();
    bytes.resize(LINE - 1, b' ');
    bytes.push(b'\n');
    let mut conn = home.start();
    conn.write(&bytes);
    assert!(matches!(conn.finish(), SystemExecReply::Completed {
        exit_code: 0,
        ..
    }));
    // With no room left for LF the frame is already too large. The worker
    // may close the pipe before the sender can write a further byte.
    bytes[LINE - 1] = b' ';
    let mut conn = home.start();
    conn.write(&bytes);
    assert_eq!(conn.finish(), SystemExecReply::Error {
        error: "request too large".into(),
    });
}

#[test]
fn unterminated_request_at_eof_is_never_dispatched() {
    let home = Home::new("echo ran > ran");
    let mut conn = home.start();
    let bytes = serde_json::to_vec(&json!({"op":SYSTEM_EXEC_COMMAND,"request":request()})).unwrap();
    conn.write(&bytes);
    drop(conn.child.stdin.take());
    denied(conn.finish());
    assert!(!home.root.join("ran").exists());
}

#[test]
fn exact_stream_limit_and_invalid_utf8() {
    let home = Home::new(
        r#"
        /bin/dd if=/dev/zero bs=65536 count=1 2>/dev/null
        printf '\377' >&2"#,
    );
    let SystemExecReply::Completed {
        stdout,
        stderr,
        exit_code: 0,
    } = home.run(request())
    else {
        panic!("capture failed");
    };
    assert_eq!(stdout, "\0".repeat(65536));
    assert_eq!(stderr, "�");
}

#[test]
fn simultaneous_floods_of_maximally_escaped_bytes_are_bounded() {
    let home = Home::new(
        "/bin/dd if=/dev/zero bs=65536 count=20 2>/dev/null &\n/bin/dd if=/dev/zero bs=65536 count=20 >&2 2>/dev/null\nwait",
    );
    let SystemExecReply::Completed {
        stdout,
        stderr,
        exit_code: 0,
    } = home.run(request())
    else {
        panic!("flood did not complete");
    };
    for text in [stdout, stderr] {
        assert_eq!(text.len(), 65536);
        assert!(
            text.strip_suffix("\n[truncated]")
                .unwrap()
                .bytes()
                .all(|b| b == 0)
        );
    }
}

// Record a real grandchild of the configured script. Keep both pipes open
// and ignore catchable termination signals throughout the tree.
const TREE: &str = r#"
trap '' TERM HUP INT
echo $$ > leader
/bin/sh -c '
    echo $$ > middle
    /bin/sh -c "echo \$\$ > leaf; exec /bin/sleep 12" &
    wait
' &
while [ ! -s leaf ]; do :; done
"#;

fn await_leaf(home: &Home) {
    let start = Instant::now();
    while !fs::read_to_string(home.root.join("leaf")).is_ok_and(|s| s.ends_with('\n')) {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "grandchild never started"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn assert_tree_stopped(home: &Home) {
    for name in ["leader", "middle", "leaf"] {
        let raw = fs::read_to_string(home.root.join(name)).unwrap();
        let pid = Pid::from_raw(raw.trim().parse().unwrap()).unwrap();
        let start = Instant::now();
        while rustix::process::test_kill_process(pid) != Err(rustix::io::Errno::SRCH) {
            // A container's PID 1 may leave dead orphans unreaped.
            #[cfg(target_os = "linux")]
            if fs::read_to_string(format!("/proc/{}/stat", raw.trim()))
                .is_ok_and(|s| s.contains(") Z "))
            {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "{name} {pid:?} survived"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn worker_deadline_caps_request_and_kills_grandchildren() {
    let mut home = Home::new(&format!("{TREE}\nwait"));
    home.config["maxTimeoutMs"] = json!(800);
    let start = Instant::now();
    let reply = home.run(request());
    assert_eq!(
        reply,
        SystemExecReply::timed_out(Duration::from_millis(800))
    );
    assert!(start.elapsed() < Duration::from_secs(3));
    assert_tree_stopped(&home);
}

#[test]
fn eof_and_termination_cancel_running_tree() {
    for signal in [None, Some(Signal::TERM), Some(Signal::HUP)] {
        let home = Home::new(&format!("{TREE}\nwait"));
        let mut conn = home.start();
        conn.send(request());
        await_leaf(&home);
        let start = Instant::now();
        if let Some(signal) = signal {
            kill_process(Pid::from_child(&conn.child), signal).unwrap();
        } else {
            drop(conn.child.stdin.take());
        }
        assert_eq!(conn.finish(), SystemExecReply::Error {
            error: "cancelled".into()
        });
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_tree_stopped(&home);
    }
}

#[test]
fn exited_leader_does_not_leave_open_pipes_or_survivors() {
    let home = Home::new(&format!("{TREE}\nprintf done; exit 3"));
    let start = Instant::now();
    assert_eq!(home.run(request()), SystemExecReply::Completed {
        stdout: "done".into(),
        stderr: String::new(),
        exit_code: 3
    });
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_tree_stopped(&home);
}

#[test]
fn shorter_request_deadline_applies_even_after_both_pipes_close() {
    let home = Home::new("exec >/dev/null 2>&1; exec /bin/sleep 5");
    let mut req = request();
    req["timeoutMs"] = json!(150);
    let start = Instant::now();
    assert_eq!(
        home.run(req),
        SystemExecReply::timed_out(Duration::from_millis(150))
    );
    assert!(start.elapsed() < Duration::from_secs(2));
}
