//! Private local scheduler connection. No credential is part of ACP's
//! command line, the chat context, the view model or the agent's environment.
use {
    super::*,
    std::{
        fs::{self, OpenOptions},
        io::{BufRead, BufReader, Write},
        net::Shutdown,
        os::unix::{fs::OpenOptionsExt, net::UnixStream, process::CommandExt},
        path::{Path, PathBuf},
        process::{Command, Stdio},
        sync::{Mutex, PoisonError},
        time::Duration,
    },
};

pub(super) fn save(path: &Path, value: &str) -> Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", request()));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(value.as_bytes())?;
    f.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(())
}

pub(super) fn read(path: &Path) -> Result<V> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

// Operator access uses a separate socket handshake and cannot be granted by MCP.
#[derive(Clone, Copy)]
pub(super) enum McpRole {
    // keep-sorted start
    Agent,
    Receiver,
    // keep-sorted end
}

impl McpRole {
    fn name(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Receiver => "receiver",
        }
    }
}

#[derive(Clone)]
pub(crate) struct Home {
    pub(super) dir: PathBuf,
    program: PathBuf,
    embedded: bool,
}

impl Home {
    pub(crate) fn new(store: &Path) -> Option<Self> {
        let custom = std::env::var_os("MOONFRAME_SCHEDULER_BIN");
        let program = custom
            .clone()
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok())?;
        let dir = store.with_extension("schedules");
        Some(Self {
            dir,
            program,
            embedded: custom.is_none(),
        })
    }

    fn args(&self, action: &str) -> Vec<String> {
        let mut args = vec![];
        if self.embedded {
            args.extend(["mcp".to_owned(), "scheduler".to_owned()])
        }
        args.extend([action.to_owned(), self.dir.to_string_lossy().into_owned()]);
        args
    }

    fn initialize(&self, token: &Path) -> Result<()> {
        fs::create_dir_all(self.dir.parent().context("Missing scheduler directory")?)?;
        let out = Command::new(&self.program)
            .args(self.args("init"))
            .stdin(Stdio::null())
            .output()?;
        ensure!(
            out.status.success(),
            "Could not initialize scheduler. Check the app installation and state directory."
        );
        let key = std::str::from_utf8(&out.stdout)?.trim();
        ensure!(key.len() == 64, "Scheduler did not return a credential.");
        save(token, key)
    }

    pub(super) fn start(&self, enable: bool) -> Result<bool> {
        let enabled = self.dir.join("enabled");
        let needs_init = !self.dir.join("operator").try_exists()?;
        let needs_enable = !enabled.try_exists()?;
        if !enable && (needs_init || needs_enable) {
            return Ok(false);
        }
        self.prepare()?;
        if needs_enable {
            save(&enabled, "1")?;
        }
        Ok(true)
    }

    /// The service running, its folder made if there is none. The chats and
    /// the plugins' jobs each ask from a thread of their own.
    pub(super) fn prepare(&self) -> Result<()> {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let token = self.dir.join("operator");
        if !token.try_exists()? {
            self.initialize(&token)?;
        }
        self.ensure_running()
    }

    /// Starts this version's service in place of the one that runs. What it
    /// keeps is on disk at every answer, so ending it loses nothing.
    pub(super) fn replace_service(&self) -> Result<()> {
        let old = moonframe_scheduler::pid(&self.dir)?;
        let old = old.and_then(rustix::process::Pid::from_raw);
        let old = old.context("Restart the computer to update the schedule service.")?;
        rustix::process::kill_process(old, rustix::process::Signal::TERM)?;
        for _ in 0..100 {
            if moonframe_scheduler::connect(&self.dir).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        self.prepare()
    }

    fn ensure_running(&self) -> Result<()> {
        if moonframe_scheduler::connect(&self.dir).is_ok() {
            return Ok(());
        }
        let mut child = Command::new(&self.program)
            .args(self.args("serve"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        thread::Builder::new()
            .name("schedule-service".into())
            .spawn(move || {
                let _ = child.wait();
            })?;
        for _ in 0..100 {
            if moonframe_scheduler::connect(&self.dir).is_ok() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(25));
        }
        bail!("Scheduler did not start. Check the app installation and state directory.")
    }

    fn connect(&self) -> Result<UnixStream> {
        let socket = moonframe_scheduler::connect(&self.dir)?;
        socket.set_read_timeout(Some(Duration::from_secs(4)))?;
        socket.set_write_timeout(Some(Duration::from_secs(4)))?;
        Ok(socket)
    }

    pub(super) fn admin(&self, op: &str, args: V) -> Result<V> {
        let key = fs::read_to_string(self.dir.join("operator"))?;
        let mut socket = self.connect()?;
        writeln!(socket, "admin {key}")?;
        let mut rpc = Rpc(BufReader::new(socket));
        rpc.write(&json!({"operation":op,"scope":"simple","args":args}))?;
        data(rpc.read()?)
    }

    fn credential(&self, name: &str, role: McpRole, current: Option<&str>) -> Result<String> {
        let path = self.dir.join(name);
        if let Ok(key) = fs::read_to_string(&path) {
            return Ok(key);
        }
        let reply = self.admin("grant", json!({"role":role.name(),"current":current}))?;
        let key = string(&reply, "token")?;
        save(&path, key)?;
        Ok(key.into())
    }

    pub(super) fn rpc(&self, role: McpRole) -> Result<Rpc> {
        let key = self.credential(role.name(), role, None)?;
        let mut socket = self.connect()?;
        writeln!(socket, "mcp {key}")?;
        let mut rpc = Rpc(BufReader::new(socket));
        rpc.request("initialize",json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"simple","version":"1"}}))?;
        rpc.write(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        Ok(rpc)
    }

    pub(super) fn register(&self, rpc: &mut Rpc) -> Result<String> {
        let r = rpc.call(
            "receiver_register",
            json!({"request_id":"simple-host-v1","installation_id":"simple",
            "modes":["chat","wake_conversation"],"background":false}),
        )?;
        Ok(string(&r, "receiver_id")?.into())
    }

    pub(super) fn pair(&self, chat: &str) -> Result<String> {
        ensure!(
            !chat.is_empty() && chat.bytes().all(|b| b.is_ascii_digit() || b == b'-'),
            "Invalid chat identifier"
        );
        let file = self.dir.join(format!("binding-{chat}"));
        if let Ok(key) = fs::read_to_string(&file) {
            return Ok(key);
        }
        let mut r = self.rpc(McpRole::Receiver)?;
        let host = self.register(&mut r)?;
        let b=r.call("receiver_bind",json!({"request_id":request(),"receiver_id":host,"label":format!("Simple chat {chat}"),"generation":1,"handle":chat}))?;
        let key = string(&b, "binding_id")?;
        save(&self.dir.join(format!("chat-{key}")), chat)?;
        save(&file, key)?;
        Ok(key.into())
    }

    pub(super) fn forget(&self, chat: &str) -> Result<()> {
        let file = self.dir.join(format!("binding-{chat}"));
        if !file.exists() {
            return Ok(());
        }
        let key = fs::read_to_string(&file)?;
        let mut rpc = self.rpc(McpRole::Receiver)?;
        let host = self.register(&mut rpc)?;
        rpc.call(
            "receiver_revoke",
            json!({"request_id":request(),"receiver_id":host,"binding_id":key}),
        )?;
        let _ = fs::remove_file(self.dir.join(format!("agent-{chat}")));
        let _ = fs::remove_file(self.dir.join(format!("chat-{key}")));
        fs::remove_file(file)?;
        Ok(())
    }

    pub(crate) fn offer(&self, chat: &str) -> Result<Option<V>> {
        if !self.start(false)? {
            return Ok(None);
        }
        let key = self.pair(chat)?;
        self.credential(&format!("agent-{chat}"), McpRole::Agent, Some(&key))?;
        let mut args = self.args("mcp");
        args.extend(["--chat".into(), chat.to_owned()]);
        Ok(Some(
            json!({"name":"moonframe-scheduler","command":self.program,"args":args,"env":[]}),
        ))
    }

    pub(super) fn subscribe(&self, tx: Sender<Event>) -> Result<Listener> {
        let mut rpc = self.rpc(McpRole::Agent)?;
        let stream = rpc.call("schedule_actions", json!({}))?;
        let id = string(&stream, "subscription_id")?;
        rpc.request(
            "resources/subscribe",
            json!({"uri":format!("schedule://subscriptions/{id}/events")}),
        )?;
        rpc.0.get_ref().set_read_timeout(None)?;
        let listener = Listener(rpc.0.get_ref().try_clone()?);
        thread::Builder::new()
            .name("schedule-events".into())
            .spawn(move || {
                while let Ok(v) = rpc.read() {
                    if v["method"] == "notifications/resources/updated"
                        && tx.send(Event::Changed).is_err()
                    {
                        return;
                    }
                }
                let _ = tx.send(Event::Disconnected);
            })?;
        Ok(listener)
    }
}

pub(super) struct Listener(UnixStream);
impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}
pub(super) struct Rpc(BufReader<UnixStream>);
impl Rpc {
    fn write(&mut self, v: &V) -> Result<()> {
        writeln!(self.0.get_mut(), "{v}")?;
        Ok(())
    }

    fn read(&mut self) -> Result<V> {
        use std::io::Read;
        let mut line = String::new();
        (&mut self.0).take(1 << 20).read_line(&mut line)?;
        ensure!(line.ends_with('\n'), "Scheduler connection closed");
        Ok(serde_json::from_str(&line)?)
    }

    fn request(&mut self, method: &str, params: V) -> Result<V> {
        let id = request();
        self.write(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        loop {
            let mut reply = self.read()?;
            if reply["id"] != id {
                continue;
            }
            ensure!(reply["error"].is_null(), "Invalid scheduler request");
            return Ok(reply["result"].take());
        }
    }

    pub(super) fn call(&mut self, name: &str, args: V) -> Result<V> {
        let mut result = self.request("tools/call", json!({"name":name,"arguments":args}))?;
        data(result["structuredContent"].take())
    }
}

fn data(mut reply: V) -> Result<V> {
    if reply["ok"] != true {
        bail!(
            "Scheduler: {}",
            reply["error"]["message"]
                .as_str()
                .unwrap_or("request failed")
        )
    }
    Ok(reply["data"].take())
}

#[test]
fn a_failed_launch_does_not_enable_the_scheduler() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let home = Home {
        dir: folder.path().to_owned(),
        program: "/usr/bin/false".into(),
        embedded: false,
    };
    save(&home.dir.join("operator"), "existing")?;
    assert!(home.start(true).is_err());
    assert!(!home.dir.join("enabled").exists());
    Ok(())
}
