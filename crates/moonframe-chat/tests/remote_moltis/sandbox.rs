//! Private fake login account and real one-connection OpenSSH processes.
//! No persistent SSH server. Dropping a connected transport models loss
//! of connectivity without stopping the remote headless worker.

use std::{
    env, fs,
    net::{Shutdown, TcpListener, TcpStream},
    os::{fd::OwnedFd, unix::fs::PermissionsExt},
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

pub(super) fn launch() {
    let dir = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let copy = |name: &str| {
        let from = env::var_os(name).unwrap_or_else(|| panic!("set {name} to an absolute path"));
        assert!(Path::new(&from).is_absolute());
        let path = dir.path().join(name);
        fs::copy(from, &path).unwrap();
        path
    };
    let helper = copy("MOONFRAME_TEST_MOLTIS_ACP");
    let old = copy("MOONFRAME_TEST_OLD_ACP");
    let mut cmd = Command::new("/usr/bin/timeout");
    cmd.env_clear().stdin(Stdio::null()).args([
        "90",
        "/usr/bin/bwrap",
        "--unshare-all",
        "--unshare-user",
        "--disable-userns",
        "--uid",
        "1000",
        "--gid",
        "1000",
        "--die-with-parent",
        "--new-session",
        "--ro-bind",
        "/usr/lib",
        "/usr/lib",
        "--ro-bind",
        "/usr/lib64",
        "/usr/lib64",
        "--ro-bind",
        "/usr/share/ca-certificates",
        "/usr/share/ca-certificates",
        "--ro-bind",
        "/usr/sbin/sshd",
        "/usr/sbin/sshd",
        "--symlink",
        "usr/bin",
        "/bin",
        "--symlink",
        "usr/lib",
        "/lib",
        "--symlink",
        "usr/lib64",
        "/lib64",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--dir",
        "/tmp",
        "--dir",
        "/etc",
        "--dir",
        "/run",
    ]);
    // Keep system Sheprd programs and the user's SSH setup out of discovery.
    for name in [
        // keep-sorted start
        "base64",
        "cat",
        "chmod",
        "cp",
        "cut",
        "dd",
        "find",
        "grep",
        "head",
        "kill",
        "mkdir",
        "mv",
        "ps",
        "rm",
        "sed",
        "setsid",
        "sh",
        "sleep",
        "sort",
        "ssh",
        "ssh-keygen",
        "stat",
        "tail",
        "tar",
        "touch",
        "tr",
        "wc",
        // keep-sorted end
    ] {
        let path = format!("/usr/bin/{name}");
        cmd.args(["--ro-bind", &path, &path]);
    }
    if env::var_os("MOONFRAME_TEST_CODEX").is_some() {
        cmd.arg("--ro-bind")
            .arg(copy("MOONFRAME_TEST_CODEX"))
            .arg("/external/codex");
    }
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/remote_moltis/fixture.sh");
    let status = cmd
        .arg("--ro-bind")
        .arg(helper)
        .args(["/bundle/share/moonframe-simple/sheprd-acp", "--ro-bind"])
        .arg(old)
        .args(["/old", "--ro-bind"])
        .arg(env::current_exe().unwrap())
        .args(["/bundle/bin/moonframe-simple", "--ro-bind"])
        .arg(fixture)
        .args([
            "/client/isolated",
            "--chdir",
            "/client",
            "--setenv",
            "HOME",
            "/client",
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--",
            "/bin/sh",
            "/client/isolated",
        ])
        .status()
        .unwrap();
    assert!(status.success(), "isolated Simple fixture failed: {status}");
}

#[derive(Default)]
struct Network {
    offline: bool,
    sockets: Vec<Arc<TcpStream>>,
}

pub(super) struct Link(Arc<Mutex<Network>>);

impl Link {
    pub(super) fn start() -> Self {
        assert_eq!(
            env::current_exe().unwrap(),
            Path::new("/bundle/bin/moonframe-simple")
        );
        assert_eq!(env::var("HOME").unwrap(), "/client");
        assert!(Path::new("/client/isolated").is_file());
        let listener = TcpListener::bind("127.0.0.1:2222").unwrap();
        let link = Self(Arc::default());
        let network = link.0.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let socket = Arc::new(stream.unwrap());
                let mut state = network.lock().unwrap();
                if state.offline {
                    continue;
                }
                state.sockets.push(socket.clone());
                drop(state);
                let network = network.clone();
                thread::spawn(move || {
                    let fd = || Stdio::from(OwnedFd::from(socket.try_clone().unwrap()));
                    let _ = Command::new("/usr/sbin/sshd")
                        .env_clear()
                        .args(["-i", "-e", "-o", "LogLevel=ERROR"])
                        .stdin(fd())
                        .stdout(fd())
                        .status()
                        .unwrap();
                    network
                        .lock()
                        .unwrap()
                        .sockets
                        .retain(|s| !Arc::ptr_eq(s, &socket));
                });
            }
        });
        link
    }

    pub(super) fn offline(&self, down: bool) {
        let mut state = self.0.lock().unwrap();
        state.offline = down;
        if down {
            for socket in &state.sockets {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }
}
