#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use {
    serde_json::{Value, json},
    std::{fs, process::Stdio, time::Duration},
    tempfile::{TempDir, tempdir},
    tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
        process::{Child, ChildStdout, Command},
        time::{sleep, timeout},
    },
};

const WAIT: Duration = Duration::from_secs(5);

struct Home(TempDir);

impl Home {
    fn new(program: &str) -> Self {
        let home = tempdir().unwrap();
        let dir = home.path().join(".config/simple");
        fs::create_dir_all(&dir).unwrap();
        let config = json!({"targets":[{"id":"box","local":{
            "program":program,"config":home.path().join("worker.json")
        }}]});
        fs::write(dir.join("targets.json"), config.to_string()).unwrap();
        Self(home)
    }

    fn command(&self, mode: &str, id: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_simple-worker-host"));
        command
            .args([mode, "--target", id])
            .env("HOME", self.0.path())
            .env("POSIXLY_CORRECT", "1")
            .current_dir(self.0.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command
    }

    fn start(&self, mode: &str, id: &str) -> Child {
        self.command(mode, id).spawn().unwrap()
    }

    async fn refused(&self, id: &str, input: &str, reason: &str) {
        let mut child = self.start("run", id);
        // An invalid target can close stdin before the write.
        if !input.is_empty() {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .await
                .unwrap();
        }
        let out = timeout(WAIT, child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        let diagnostic = String::from_utf8(out.stderr).unwrap();
        assert!(diagnostic.contains(reason), "{diagnostic}");
        assert!(!diagnostic.contains("SECRET"));
    }
}

#[tokio::test]
async fn mcp_preflight_validates_before_reading_and_never_starts_the_worker() {
    let home = Home::new("/usr/bin/tee");
    for (id, code) in [("box", 0), ("bad.id", 2), ("missing", 2)] {
        let out = timeout(WAIT, home.command("mcp", id).stdin(Stdio::null()).output())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        assert!(out.stdout.is_empty());
        assert_eq!(out.stderr.is_empty(), code == 0);
    }

    // Holding stdin open catches a host that waits for EOF before validation.
    let mut child = home.start("mcp", "missing");
    let _stdin = child.stdin.take().unwrap();
    let status = timeout(WAIT, child.wait()).await.unwrap().unwrap();
    assert_eq!(status.code(), Some(2));
    assert!(!home.0.path().join("worker.json").exists());
}

#[tokio::test]
async fn run_refuses_before_dispatch() {
    let home = Home::new("/usr/bin/true");
    home.refused("bad.id", "", "invalid target").await;
    home.refused("other", "", "unknown target").await;
    home.refused("box", r#"{"program":"test","timeoutMs":1} {}"#, "invalid")
        .await;
    home.refused("box", &" ".repeat(1_048_577), "input too large")
        .await;
    home.refused(
        "box",
        r#"{"program":"test","env":{"TOKEN":"SECRET"},"timeoutMs":1}"#,
        "forbidden",
    )
    .await;
    home.refused("box", r#"{"program":"test","timeoutMs":1}"#, "worker hello")
        .await;
}

struct Client {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
}

impl Client {
    async fn open(home: &Home) -> Self {
        let mut child = home.start("mcp", "box");
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut client = Self { child, lines };
        let early = client.ask(0, "tools/list", json!({})).await;
        assert_eq!(early["error"]["code"], -32600);
        let init = client.ask(1,"initialize",json!({
            "protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}
        })).await;
        assert_eq!(init["result"]["serverInfo"]["name"], "simple-worker");
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(init["result"]["capabilities"], json!({"tools":{}}));
        client
            .send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await;
        client
    }

    async fn send(&mut self, msg: Value) {
        let line = format!("{msg}\n");
        timeout(
            WAIT,
            self.child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(line.as_bytes()),
        )
        .await
        .unwrap()
        .unwrap();
    }

    async fn ask(&mut self, id: u32, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await;
        let line = timeout(WAIT, self.lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], id);
        response
    }

    async fn close(mut self) {
        drop(self.child.stdin.take());
        assert!(
            timeout(WAIT, self.child.wait())
                .await
                .unwrap()
                .unwrap()
                .success()
        );
        assert!(self.lines.next_line().await.unwrap().is_none());
    }
}

fn call(args: Value) -> Value {
    json!({"name":"worker_exec","arguments":args})
}

#[tokio::test]
async fn only_one_tool_and_no_retargeting() {
    let home = Home::new("/usr/bin/true");
    let mut client = Client::open(&home).await;
    let list = client.ask(2, "tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    let [tool] = tools.as_slice() else {
        panic!("expected worker_exec only")
    };
    assert_eq!(tool["name"], "worker_exec");
    assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    assert!(tool["description"].as_str().unwrap().contains("box"));
    let good = json!({"program":"test","timeoutMs":10});
    let mut invalid = vec![
        json!({"name":"shell","arguments":good}),
        json!({"name":"worker_exec","arguments":good,"target":"other"}),
        call(json!({"program":"test"})),
        call(json!(["test", [], null, {}, 10])),
    ];
    for (k, v) in [
        ("program", json!("/bin/sh")),
        ("args", json!("--flag")),
        ("cwd", json!("../elsewhere")),
        ("cwd", json!("/tmp")),
        ("cwd", Value::Null),
        ("env", json!({"PATH":"SECRET"})),
        ("timeoutMs", json!(0)),
        ("timeoutMs", json!(300001)),
        ("target", json!("other")),
        ("destination", json!("other")),
        ("credentials", json!("SECRET")),
        ("flags", json!(["-A"])),
        ("args", json!(["\0"])),
    ] {
        let mut bad = good.clone();
        bad[k] = v;
        invalid.push(call(bad));
    }
    for (index, params) in invalid.into_iter().enumerate() {
        let response = client.ask(3 + index as u32, "tools/call", params).await;
        assert_eq!(response["error"]["code"], -32602, "{response}");
        assert!(!response.to_string().contains("SECRET"));
    }
    let response = client.ask(100, "tools/call", call(good)).await;
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert!(response.to_string().contains("box"));
    assert!(response.to_string().contains("not dispatched"));
    client.close().await;
}

#[tokio::test]
async fn cancellation_and_disconnect_close_a_waiting_child() {
    // tee opens all three literal filenames in the temp directory, then
    // waits for stdin. It never speaks the protocol or receives a request.
    let home = Home::new("/usr/bin/tee");
    let mut client = Client::open(&home).await;
    let marker = home.0.path().join("worker.json");
    let params = call(json!({"program":"test","timeoutMs":300000}));
    for id in [10, 20] {
        client
            .send(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":params}))
            .await;
        timeout(WAIT, async {
            while !marker.exists() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"");
        client.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id+1}})).await;
        let busy = client.ask(id + 2, "tools/call", params.clone()).await;
        assert!(busy.to_string().contains("busy"));
        if id == 10 {
            fs::remove_file(&marker).unwrap();
            client.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}})).await;
            assert_eq!(client.ask(15, "ping", json!({})).await["result"], json!({}));
        }
    }
    client.close().await;
    assert_eq!(fs::read(marker).unwrap(), b"");
}
