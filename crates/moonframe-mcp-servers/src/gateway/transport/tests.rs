#![allow(clippy::unwrap_used)]

use {
    super::*,
    herdr_mcp::{Call, Tool, ToolResult, UnknownTool},
    std::{io::BufReader, net::Shutdown, os::unix::net::UnixStream},
};

struct Waiting {
    started: mpsc::Sender<()>,
    resume: mpsc::Receiver<()>,
}

impl Handler for Waiting {
    fn tools(&mut self) -> Vec<Tool> {
        Vec::new()
    }

    fn call(&mut self, call: Call) -> Result<ToolResult, UnknownTool> {
        if call.name == "wait" {
            self.started.send(()).unwrap();
            self.resume.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        Ok(ToolResult::text("x".repeat(herdr_mcp::MAX_MESSAGE)))
    }
}

#[test]
fn pings_and_cancellations_work_while_asking_and_large_results_still_fit() {
    let (mut client, server) = UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let (started, waiting) = mpsc::channel();
    let (resume, go) = mpsc::channel();
    let info = ServerInfo {
        name: "test".into(),
        title: None,
        version: "1".into(),
    };
    let task = thread::spawn(move || {
        serve(
            info,
            BufReader::new(server.try_clone().unwrap()),
            server,
            Waiting {
                started,
                resume: go,
            },
        )
    });
    let mut replies = BufReader::new(client.try_clone().unwrap()).lines();
    let mut reply = || serde_json::from_str::<Value>(&replies.next().unwrap().unwrap()).unwrap();
    writeln!(client, "{}", json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})).unwrap();
    assert_eq!(reply()["id"], 1);
    let call =
        |id, name| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name}});
    writeln!(client, "{}", call(2, "wait")).unwrap();
    waiting.recv_timeout(Duration::from_secs(5)).unwrap();
    writeln!(client, "{}", call(3, "queued")).unwrap();
    for id in [2, 3] {
        writeln!(
            client,
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}})
        )
        .unwrap();
    }
    writeln!(
        client,
        "{}",
        json!({"jsonrpc":"2.0","id":4,"method":"ping"})
    )
    .unwrap();
    assert_eq!(reply()["id"], 4);
    resume.send(()).unwrap();
    writeln!(client, "{}", call(5, "large")).unwrap();
    let result = reply();
    assert_eq!(result["id"], 5);
    assert_eq!(
        result["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .len(),
        herdr_mcp::MAX_MESSAGE
    );
    client.shutdown(Shutdown::Write).unwrap();
    task.join().unwrap().unwrap();
}
