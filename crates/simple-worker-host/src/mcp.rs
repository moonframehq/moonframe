use {
    crate::{
        config::Target,
        output,
        worker::{self, Failure, MAX_MS, Request},
    },
    moonkit_exec::SystemExecReply,
    serde::Deserialize,
    serde_json::{Value, json, value::RawValue},
    std::sync::Arc,
    tokio::{
        io::{self, BufReader},
        sync::oneshot,
        task::JoinHandle,
    },
};

const TOOL: &str = "worker_exec";

fn catalog(target: &str) -> Value {
    json!({"tools":[{
        "name": TOOL,
        "description": format!("Run one authorized operation on worker {target}. Exact literal args only. Other tools still run on the chat host. Never retry an unknown outcome."),
        "inputSchema":{
            "type":"object","additionalProperties":false,"required":["program","timeoutMs"],
            "properties":{
                "program":{"type":"string","minLength":1,"description":"Worker operation name"},
                "args":{"type":"array","items":{"type":"string"}},
                "cwd":{"type":"string","description":"Relative to worker root"},
                "env":{"type":"object","additionalProperties":{"type":"string"},"description":"Moonkit terminal and locale keys only"},
                "timeoutMs":{"type":"integer","minimum":1,"maximum":MAX_MS}
            }
        }
    }]})
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn success(id: &Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

fn bounded(mut text: String) -> String {
    const CAP: usize = 32 * 1024;
    const MARKER: &str = "\n[truncated]";
    if text.len() > CAP {
        text.truncate(text.floor_char_boundary(CAP - MARKER.len()));
        text.push_str(MARKER);
    }
    text
}

fn result(id: &Value, target: &str, outcome: Result<SystemExecReply, Failure>) -> Value {
    let (failed, text) = match outcome {
        Ok(SystemExecReply::Completed {
            stdout,
            stderr,
            exit_code,
        }) => (
            exit_code != 0,
            format!(
                "target: {target}\nexitCode: {exit_code}\nstdout:\n{}\nstderr:\n{}",
                bounded(stdout),
                bounded(stderr)
            ),
        ),
        Ok(SystemExecReply::Error { error }) => (
            true,
            format!("target: {target}\nworker error: {}", bounded(error)),
        ),
        Err(failure) => (true, format!("target: {target}\n{failure}")),
    };
    success(
        id,
        json!({"content":[{"type":"text","text":text}],"isError":failed}),
    )
}

struct Active {
    id: Value,
    cancel: oneshot::Sender<()>,
    task: JoinHandle<Result<SystemExecReply, Failure>>,
}

impl Active {
    fn start(id: Value, target: Arc<Target>, request: Request) -> Self {
        let (cancel, cancelled) = oneshot::channel();
        let task = tokio::spawn(async move {
            worker::execute(&target, request, async {
                let _ = cancelled.await;
            })
            .await
        });
        Self { id, cancel, task }
    }

    async fn stop(self) {
        let _ = self.cancel.send(());
        // Reap before admitting another call. Cancelled requests get no reply.
        let _ = self.task.await;
    }
}

#[derive(PartialEq)]
enum Phase {
    // keep-sorted start
    AwaitingInitialized,
    New,
    Ready,
    // keep-sorted end
}

struct Session {
    target: Arc<Target>,
    phase: Phase,
    active: Option<Active>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call<'a> {
    name: String,
    #[serde(borrow)]
    arguments: &'a RawValue,
    #[serde(rename = "_meta", default)]
    _meta: Option<serde_json::Map<String, Value>>,
}

impl Session {
    async fn handle(&mut self, bytes: &[u8]) -> Option<Value> {
        let Ok(msg) = serde_json::from_slice::<Value>(bytes) else {
            return Some(error(&Value::Null, -32700, "Parse error"));
        };
        let id = &msg["id"];
        let params = &msg["params"];
        let Some(method) = msg["method"].as_str().filter(|_| msg["jsonrpc"] == "2.0") else {
            return Some(error(&Value::Null, -32600, "Invalid request"));
        };
        if msg.get("id").is_none() {
            match method {
                "notifications/initialized" if self.phase == Phase::AwaitingInitialized => {
                    self.phase = Phase::Ready
                },
                "notifications/cancelled" => {
                    if let Some(active) = self.active.take_if(|a| a.id == params["requestId"]) {
                        active.stop().await;
                    }
                },
                _ => {},
            }
            return None;
        }
        if !(id.is_i64() || id.is_u64() || id.as_str().is_some_and(|s| s.len() <= 256)) {
            return Some(error(&Value::Null, -32600, "Invalid request id"));
        }
        if self.active.as_ref().is_some_and(|a| a.id == *id) {
            return Some(error(&Value::Null, -32600, "Duplicate active request id"));
        }
        let reply = match method {
            "ping" => success(id, json!({})),
            "initialize" if self.phase == Phase::New => {
                let Some(version) = params["protocolVersion"].as_str() else {
                    return Some(error(id, -32602, "Missing protocolVersion"));
                };
                let protocol = match version {
                    "2024-11-05" | "2025-03-26" | "2025-06-18" => version,
                    _ => "2025-11-25",
                };
                self.phase = Phase::AwaitingInitialized;
                success(
                    id,
                    json!({
                        "protocolVersion":protocol,"capabilities":{"tools":{}},
                        "serverInfo":{"name":"simple-worker","version":env!("CARGO_PKG_VERSION")}
                    }),
                )
            },
            "initialize" => error(id, -32600, "Already initialized"),
            _ if self.phase != Phase::Ready => error(id, -32600, "Initialization required"),
            "tools/list" => success(id, catalog(self.target.id())),
            "tools/call" => return self.call(id, bytes, params),
            _ => error(id, -32601, "Method not found"),
        };
        Some(reply)
    }

    fn call(&mut self, id: &Value, bytes: &[u8], params: &Value) -> Option<Value> {
        // Decode from the wire so duplicate request fields cannot collapse
        // into a different command through a JSON map round trip.
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Rpc<'a> {
            #[serde(rename = "jsonrpc")]
            _jsonrpc: &'a RawValue,
            #[serde(rename = "id")]
            _id: &'a RawValue,
            #[serde(rename = "method")]
            _method: &'a RawValue,
            #[serde(borrow)]
            params: Call<'a>,
        }
        let Ok(rpc) = serde_json::from_slice::<Rpc>(bytes) else {
            return Some(error(id, -32602, "Invalid worker_exec parameters"));
        };
        if !params.is_object()
            || rpc.params.name != TOOL
            || params["arguments"].get("cwd").is_some_and(Value::is_null)
        {
            return Some(error(
                id,
                -32602,
                "Expected worker_exec with valid arguments",
            ));
        }
        let request = match Request::parse(rpc.params.arguments.get().as_bytes()) {
            Ok(request) => request,
            Err(reason) => return Some(error(id, -32602, &reason.to_string())),
        };
        if self.active.is_some() {
            return Some(result(
                id,
                self.target.id(),
                Err(Failure::Refused("worker busy")),
            ));
        }
        self.active = Some(Active::start(id.clone(), self.target.clone(), request));
        None
    }

    async fn listen(&mut self) -> io::Result<()> {
        let mut stdin = BufReader::new(io::stdin());
        loop {
            // Keep a partial frame across a call completion.
            let read = worker::line(&mut stdin);
            tokio::pin!(read);
            let frame = if let Some(active) = &mut self.active {
                tokio::select! {
                    frame = &mut read => frame?,
                    outcome = &mut active.task => {
                        let outcome = outcome.unwrap_or(Err(Failure::Unknown("task stopped")));
                        let response = result(&active.id, self.target.id(), outcome);
                        self.active = None;
                        output(serde_json::to_vec(&response)?).await?;
                        read.await?
                    }
                }
            } else {
                read.await?
            };
            let Some(frame) = frame else {
                return Ok(());
            };
            if let Some(reply) = self.handle(&frame).await {
                output(serde_json::to_vec(&reply)?).await?;
            }
        }
    }
}

pub(crate) async fn serve(target: Target) -> io::Result<()> {
    let mut session = Session {
        target: Arc::new(target),
        phase: Phase::New,
        active: None,
    };
    let status = session.listen().await;
    if let Some(active) = session.active {
        active.stop().await;
    }
    status
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            LIMIT,
            mcp::{bounded, result},
            worker::Failure,
        },
        moonkit_exec::SystemExecReply,
        serde_json::json,
    };

    #[test]
    fn truncation_marker_fits_inside_the_stream_limit() {
        let exact = "x".repeat(32 * 1024);
        assert_eq!(bounded(exact.clone()), exact);
        let long = bounded("☾".repeat(12_000));
        assert!(long.len() <= 32 * 1024);
        assert!(long.ends_with("\n[truncated]"));
    }

    #[test]
    fn tool_results_mark_failures_and_bound_encoded_output() {
        let reply = SystemExecReply::Completed {
            stdout: "\0".repeat(500000),
            stderr: "é".repeat(100000),
            exit_code: 7,
        };
        let response = result(&json!(1), "box", Ok(reply));
        let text = response["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("target: box\nexitCode: 7"));
        assert!(text.contains("[truncated]"));
        assert_eq!(response["result"]["isError"], true);
        assert!(response.to_string().len() < LIMIT as usize);
        let lost = result(&json!(2), "box", Err(Failure::Unknown("EOF")));
        assert!(lost.to_string().contains("Do not retry"));
    }
}
