//! Logging in with the SSH key made for agents, over the sockets a chat's
//! programs ask at.

use {
    super::ssh::{Fixture, chat, key},
    crate::{
        agents::{self, Asker, Listens},
        chats::{self, Chat, offer_chats},
        key::{KIND, Private, blob_of},
        signer::Open,
        wire::{Reader, Talk, string},
    },
    ed25519_dalek::{Signature, VerifyingKey},
    moonframe_core::Data,
    moonframe_providers::Handle,
    serde_json::json,
    std::{
        io::{Read as _, Write as _},
        os::unix::net::UnixStream,
        path::Path,
        process::{Command, Stdio},
        sync::Arc,
    },
};

const FAILED: &[u8] = &[5];

fn handle(dir: &Path) -> Handle {
    std::fs::create_dir_all(dir).unwrap();
    Handle::new("env", dir, Data::Nil, Arc::new(|_| {}))
}

fn strings(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        string(&mut out, part);
    }
    out
}

/// What `ssh` has signed to log in as `me`.
fn login(session: &[u8], method: &[u8], blob: &[u8]) -> Vec<u8> {
    let mut data = strings(&[session]);
    data.push(50);
    data.extend(strings(&[b"me", b"ssh-connection", method]));
    data.push(1);
    data.extend(strings(&[KIND.as_bytes(), blob]));
    data
}

fn sign(blob: &[u8], data: &[u8]) -> Vec<u8> {
    let mut asked = vec![13];
    asked.extend(strings(&[blob, data]));
    asked.extend([0; 4]);
    asked
}

fn bind(session: &[u8], forwards: bool) -> Vec<u8> {
    let mut asked = vec![27];
    asked.extend(strings(&[
        b"session-bind@openssh.com",
        b"host key",
        session,
        b"signature",
    ]));
    asked.push(u8::from(forwards));
    asked
}

#[test]
fn only_a_login_is_signed() {
    let private = Private::generate().unwrap();
    let public = private.public();
    let blob = blob_of(&public).unwrap();
    let ask =
        |talk: &mut Talk, asked: &[u8]| talk.answer(asked, &blob, |data| Some(private.sign(data)));
    let good = login(b"one", b"publickey", &blob);
    let answer = ask(&mut Talk::default(), &sign(&blob, &good));
    let mut read = Reader(answer.strip_prefix(&[14]).unwrap());
    let mut signature = Reader(read.string().unwrap());
    assert_eq!(signature.string().unwrap(), KIND.as_bytes());
    let signature = Signature::from_slice(signature.string().unwrap()).unwrap();
    let mut own = Reader(&blob);
    own.string().unwrap();
    let own = VerifyingKey::try_from(own.string().unwrap()).unwrap();
    own.verify_strict(&good, &signature).unwrap();

    // One that names the host's key too.
    let mut bound = login(b"one", b"publickey-hostbound-v00@openssh.com", &blob);
    bound.extend(strings(&[b"host key"]));
    assert_eq!(ask(&mut Talk::default(), &sign(&blob, &bound))[0], 14);

    let other = blob_of(&Private::generate().unwrap().public()).unwrap();
    let mut more = good.clone();
    more.push(0);
    for (key, data) in [
        // A file's signature, as `ssh-keygen -Y sign` and Git ask for.
        (&blob, b"SSHSIG\0\0\0\x03git".to_vec()),
        (&blob, Vec::new()),
        (&blob, more),
        (&blob, good[..good.len() - 1].to_vec()),
        (&blob, login(b"one", b"password", &blob)),
        (&blob, login(b"one", b"publickey", &other)),
        (&other, good.clone()),
    ] {
        assert_eq!(ask(&mut Talk::default(), &sign(key, &data)), FAILED);
    }
    // Nor is anything else done: add, remove, lock, an unknown extension.
    for asked in [&[][..], &[17], &[19], &[22], &[27, 0, 0, 0, 0], &[13], &[
        255,
    ]] {
        assert_eq!(ask(&mut Talk::default(), asked), FAILED);
    }
}

#[test]
fn a_host_the_agent_is_forwarded_to_logs_in_nowhere() {
    let private = Private::generate().unwrap();
    let blob = blob_of(&private.public()).unwrap();
    let ask =
        |talk: &mut Talk, asked: &[u8]| talk.answer(asked, &blob, |data| Some(private.sign(data)));
    let login = |session: &[u8]| sign(&blob, &login(session, b"publickey", &blob));
    let mut talk = Talk::default();
    assert_eq!(ask(&mut talk, &bind(b"one", false)), [6]);
    assert_eq!(ask(&mut talk, &login(b"two")), FAILED);
    assert_eq!(ask(&mut talk, &login(b"one"))[0], 14);
    // It can't become another session's.
    assert_eq!(ask(&mut talk, &bind(b"two", false)), FAILED);
    assert_eq!(ask(&mut talk, &login(b"two")), FAILED);

    let mut talk = Talk::default();
    assert_eq!(ask(&mut talk, &bind(b"one", true)), FAILED);
    assert_eq!(ask(&mut talk, &bind(b"two", false)), FAILED);
    for session in [b"one", b"two"] {
        assert_eq!(ask(&mut talk, &login(session)), FAILED);
    }
    assert_eq!(ask(&mut talk, &[11]), FAILED);
}

#[test]
fn a_private_half_is_read_only_for_its_own_public_one() {
    let (one, two) = (Private::generate().unwrap(), Private::generate().unwrap());
    assert!(Private::from_kept(&one.to_kept(), &one.public()).is_some());
    assert!(Private::from_kept(&one.to_kept(), &two.public()).is_none());
    assert!(Private::from_kept(&"damaged".to_owned().into(), &one.public()).is_none());
}

/// Asks the signer at `socket` which keys it has: its answer, if any.
fn listed(socket: &Path) -> Option<Vec<u8>> {
    let mut stream = UnixStream::connect(socket).unwrap();
    // It may have hung up already.
    let _ = stream.write_all(&[0, 0, 0, 1, 11]);
    let mut length = [0; 4];
    stream.read_exact(&mut length).ok()?;
    let mut answer = vec![0; u32::from_be_bytes(length) as usize];
    stream.read_exact(&mut answer).ok()?;
    Some(answer)
}

#[test]
fn a_program_outside_the_chat_is_not_answered() {
    let own = Fixture::new("outside");
    let (asker, _asks) = Asker::new(&handle(&own.root));
    let public = Private::generate().unwrap().public();
    // A chat of this very test: it, and what started it, are found.
    let inside = Open::start(std::process::id(), &public, asker.clone()).unwrap();
    assert_eq!(listed(inside.path()).unwrap()[0], 12);
    assert!(chats::descends(
        std::process::id(),
        std::os::unix::process::parent_id()
    ));
    // Another program's: this test is none of its own.
    let mut other = Command::new("sleep").arg("60").spawn().unwrap();
    assert!(chats::descends(other.id(), std::process::id()));
    let outside = Open::start(other.id(), &public, asker).unwrap();
    assert_eq!(listed(outside.path()), None);
    other.kill().unwrap();
    other.wait().unwrap();
    // Closed, it leaves nothing.
    let path = inside.path().to_owned();
    drop(inside);
    assert!(UnixStream::connect(&path).is_err());
}

#[test]
fn a_key_no_longer_given_signs_no_more() {
    let mut own = Fixture::new("revoked");
    own.ask("claude", &[]).unwrap();
    let public = key(&own.env.vars[0]).public.clone();
    let id = own.env.vars[0].id;
    assert!(own.env.sign(&chat("claude"), &public, b"x").is_ok());
    let codex = json!({ "kind": "agents", "agents": ["codex"] });
    own.save(json!({ "id": id, "name": "AGENT_SSH_KEY", "scope": codex }));
    assert!(own.env.sign(&chat("claude"), &public, b"x").is_err());
    assert!(own.env.sign(&chat("codex"), &public, b"x").is_ok());
    own.env.manage(&json!({ "delete": id }));
    assert!(own.env.sign(&chat("codex"), &public, b"x").is_err());
}

/// From the server an agent starts, over the socket, to the provider; then a
/// login of the real `ssh` to the real `sshd`, where there is one.
#[test]
fn a_chat_is_let_in_and_logs_in() {
    let _serial = super::CHAT_TEST.lock().unwrap();
    let mut own = Fixture::new("server");
    let host = handle(&own.root);
    let listens = Listens::start(&host).unwrap();
    let socket = agents::address(&own.root, None);
    let ask = {
        let socket = socket.clone();
        move || {
            let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "ssh_key", "arguments": { "hosts": ["web1"] } } });
            let mut output = Vec::new();
            agents::serve(&socket, format!("{call}\n").as_bytes(), &mut output).unwrap();
            String::from_utf8(output).unwrap()
        }
    };
    // No chat runs it.
    offer_chats(Vec::new);
    assert!(ask().contains("Only a chat this app started"));
    let running = Chat {
        folder: Some(own.root.clone()),
        ..chat("codex")
    };
    let runs = running.clone();
    offer_chats(move || vec![runs.clone()]);
    own.env.listen(listens);
    let agent = std::thread::spawn(ask);
    while !agent.is_finished() {
        own.env.answer_agents();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let told = agent.join().unwrap();
    assert!(
        told.contains("ssh-ed25519") && told.contains("Noted."),
        "{told}"
    );
    let public = key(&own.env.vars[0]).public.clone();
    let (_, after) = told.split_once("IdentityAgent='").unwrap();
    let signer = after.split_once('\'').unwrap().0.to_owned();
    assert_eq!(listed(Path::new(&signer)).unwrap()[0], 12);

    let Some(sshd) = Sshd::start(&own.root, &public) else {
        return;
    };
    let file = secrecy::ExposeSecret::expose_secret(&own.env.vars[0].value).to_owned();
    let mut says = |forward: &str, command: &str| {
        let mut ssh = sshd.ssh(&file, &signer, forward, command);
        while ssh.try_wait().unwrap().is_none() {
            own.env.answer_agents();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let output = ssh.wait_with_output().unwrap();
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        (
            String::from_utf8_lossy(&output.stdout).trim().to_owned(),
            error,
        )
    };
    let (said, error) = says("no", "echo let in");
    assert_eq!(said, "let in", "{error}");
    // Forwarded all the same, the host reaches the socket and gets nothing.
    let (said, error) = says(
        "yes",
        "test -S \"$SSH_AUTH_SOCK\" && echo reached; ssh-add -L 2>/dev/null || echo refused",
    );
    assert_eq!(said, "reached\nrefused", "{error}");
}

/// The system's own server, for this test alone; none where it can't run.
struct Sshd {
    child: std::process::Child,
    port: u16,
    root: std::path::PathBuf,
}

impl Sshd {
    fn start(root: &Path, public: &str) -> Option<Self> {
        let program = Path::new("/usr/sbin/sshd");
        // It lets in only the user it runs as, and CI's may have no login.
        if !program.is_file() || std::env::var_os("MOONFRAME_TEST_SSHD").is_none() {
            return None;
        }
        let host_key = root.join("host_key");
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&host_key)
            .status()
            .unwrap();
        assert!(made.success());
        std::fs::write(root.join("authorized"), format!("{public}\n")).unwrap();
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let child = Command::new(program)
            .args(["-D", "-e", "-f", "/dev/null", "-p", &port.to_string()])
            .arg("-h")
            .arg(&host_key)
            .args(["-o", "ListenAddress=127.0.0.1", "-o", "StrictModes=no"])
            .args(["-o", "PidFile=none", "-o", "UsePAM=no", "-o"])
            .arg(format!(
                "AuthorizedKeysFile={}",
                root.join("authorized").display()
            ))
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        for _ in 0..200 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Some(Self {
            child,
            port,
            root: root.to_owned(),
        })
    }

    fn ssh(&self, public: &str, signer: &str, forward: &str, command: &str) -> std::process::Child {
        Command::new("ssh")
            .args(["-F", "/dev/null", "-i", public, "-o"])
            .arg(format!("IdentityAgent={signer}"))
            .args(["-o", "IdentitiesOnly=yes", "-o"])
            .arg(format!("ForwardAgent={forward}"))
            .args(["-o", "ControlPath=none", "-o", "BatchMode=yes"])
            .args(["-o", "StrictHostKeyChecking=accept-new", "-o"])
            .arg(format!(
                "UserKnownHostsFile={}",
                self.root.join("known").display()
            ))
            .args(["-p", &self.port.to_string(), "127.0.0.1", command])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// An agent runs as it asks, and may move folders and put links in their
/// place: neither its chat's nor the key's is looked up again.
#[test]
fn a_folder_swapped_as_the_agent_runs_gives_no_key() {
    use std::{fs, os::unix::fs::symlink};
    let mut own = Fixture::new("swapped");
    fs::create_dir_all(&own.root).unwrap();
    let root = own.root.canonicalize().unwrap();
    let (work, other) = (root.join("work"), root.join("other"));
    fs::create_dir_all(work.join("app")).unwrap();
    fs::create_dir_all(&other).unwrap();
    let within = |folder: &Path| Chat {
        folder: folder.canonicalize().ok(),
        ..chat("claude")
    };
    let (inside, outside) = (within(&work.join("app")), within(&other));
    let ask = |own: &mut Fixture, chat: &Chat| {
        own.env
            .key_for(chat, &json!([]), |_, _| Ok("/run/key.sock".into()))
    };
    ask(&mut own, &inside).unwrap();
    let public = key(&own.env.vars[0]).public.clone();
    let id = own.env.vars[0].id;
    let limit = |own: &mut Fixture, folder: &Path, hosts: &[&str]| {
        let scope = json!({ "kind": "folder", "folder": folder });
        own.save(json!({ "id": id, "name": "AGENT_SSH_KEY", "scope": scope, "hosts": hosts }))
    };
    assert!(limit(&mut own, &work, &[])["saved"].is_u64());
    let check = |own: &mut Fixture| {
        assert!(ask(own, &inside).is_ok());
        assert!(own.env.sign(&inside, &public, b"x").is_ok());
        assert!(ask(own, &outside).unwrap_err().contains("not for you"));
        assert!(own.env.sign(&outside, &public, b"x").is_err());
    };
    check(&mut own);
    // Its own folder now leads to the key's.
    fs::rename(&other, root.join("away")).unwrap();
    symlink(&work, &other).unwrap();
    check(&mut own);
    // The key's now leads to its own, also once the user saves its hosts.
    fs::remove_file(&other).unwrap();
    fs::rename(root.join("away"), &other).unwrap();
    fs::rename(&work, root.join("away")).unwrap();
    symlink(&other, &work).unwrap();
    check(&mut own);
    assert!(limit(&mut own, &work, &["web1"])["saved"].is_u64());
    check(&mut own);
    // A chat whose folder is not known gets no folder's key.
    let unknown = Chat {
        folder: None,
        ..chat("claude")
    };
    assert!(ask(&mut own, &unknown).is_err());
    // Nor is the key limited to a folder that is not there.
    let answer = limit(&mut own, &root.join("none"), &["db"]);
    assert!(answer["error"].as_str().unwrap().contains("no folder here"));
    assert_eq!(key(&own.env.vars[0]).hosts, ["web1"]);
    check(&mut own);
}
