//! A keyless OpenAI-compatible endpoint. Each response chunk is withheld
//! until the preceding one appears in the native Simple chat view.
use {
    serde_json::{Value, json},
    std::{
        io::{BufRead, BufReader, Read, Write},
        net::{TcpListener, TcpStream},
        sync::mpsc,
        thread,
        time::Duration,
    },
};

pub(super) const MODEL: &str = "z-selected";
pub(super) const FIRST: &str = "visible-before-disconnect";
pub(super) const SECOND: &str = "visible-after-reconnect";

fn request(listener: &TcpListener, route: &str) -> (TcpStream, Value) {
    let (socket, peer) = listener.accept().unwrap();
    assert!(peer.ip().is_loopback());
    socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.starts_with(route), "{line}");
    let mut length = 0usize;
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        assert!(!lower.starts_with("authorization:") && !lower.contains("synthetic-local-only"));
        if let Some(value) = lower.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    assert!(length < 1024 * 1024);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    assert!(!String::from_utf8_lossy(&body).contains("synthetic-local-only"));
    let value = if length == 0 {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    (reader.into_inner(), value)
}

pub(super) struct Provider {
    listener: TcpListener,
    pub(super) url: String,
}

impl Provider {
    pub(super) fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        Self { listener, url }
    }

    pub(super) fn discover(&self) -> thread::JoinHandle<()> {
        let listener = self.listener.try_clone().unwrap();
        thread::spawn(move || {
            let (mut socket, _) = request(&listener, "GET /v1/models ");
            let list = json!({"data":[{"id":"a-default"},{"id":MODEL}]}).to_string();
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{list}", list.len()).unwrap();
        })
    }

    pub(super) fn answer(&self) -> (mpsc::Sender<()>, thread::JoinHandle<()>) {
        let listener = self.listener.try_clone().unwrap();
        let (tx, rx) = mpsc::channel();
        let task = thread::spawn(move || {
            let (mut socket, body) = request(&listener, "POST /v1/chat/completions ");
            assert_eq!(body["model"], MODEL);
            assert_eq!(body["stream"], true);
            assert!(body["messages"].to_string().contains("Only on remote"));
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            for part in [FIRST, SECOND] {
                let delta = json!({"choices":[{"index":0,"delta":{"content":part}}]});
                write!(socket, "data: {delta}\n\n").unwrap();
                rx.recv_timeout(Duration::from_secs(35)).unwrap();
            }
            let end = json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]});
            write!(socket, "data: {end}\n\ndata: [DONE]\n\n").unwrap();
        });
        (tx, task)
    }

    pub(super) fn unused(&self) {
        self.listener.set_nonblocking(true).unwrap();
        assert!(
            matches!(self.listener.accept(),Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
        );
        self.listener.set_nonblocking(false).unwrap();
    }

    pub(super) fn resumed(&self) -> thread::JoinHandle<()> {
        let listener = self.listener.try_clone().unwrap();
        thread::spawn(move || {
            let (mut socket, body) = request(&listener, "POST /v1/chat/completions ");
            assert_eq!(body["model"], MODEL);
            let messages = body["messages"].to_string();
            for expected in ["Only on remote", FIRST, SECOND, "After restore"] {
                assert!(messages.contains(expected), "missing {expected}");
            }
            assert!(!messages.contains("Independent agent"));
            assert!(!messages.contains("Rejected while paused"));
            assert!(!messages.contains("Held during launch"));
            let delta = json!({"choices":[{"index":0,"delta":{"content":"Matched history"},"finish_reason":"stop"}]});
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {delta}\n\ndata: [DONE]\n\n").unwrap();
        })
    }

    pub(super) fn codex(&self) -> thread::JoinHandle<()> {
        let home = std::path::Path::new("/home/box/.codex");
        std::fs::create_dir_all(home).unwrap();
        std::fs::write(
            home.join("config.toml"),
            format!(
                r#"
model = "gpt-5.4"
model_provider = "fixture"
check_for_update_on_startup = false
[model_providers.fixture]
name = "Fixture"
base_url = "{}"
wire_api = "responses"
requires_openai_auth = false
supports_websockets = false
"#,
                self.url
            ),
        )
        .unwrap();

        let listener = self.listener.try_clone().unwrap();
        thread::spawn(move || {
            let (mut socket, body) = request(&listener, "POST /v1/responses ");
            assert_eq!(body["stream"], true);
            let input = body["input"].to_string();
            assert!(input.contains("Independent agent"));
            for private in [
                "Only on remote",
                FIRST,
                SECOND,
                "Rejected while paused",
                "Held during launch",
            ] {
                assert!(!input.contains(private));
            }
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            let mut response =
                json!({"id":"resp_1","status":"in_progress","model":body["model"],"output":[]});
            let mut item = json!({"id":"msg_1","role":"assistant","content":[],"type":"message"});
            let mut part = json!({"type":"output_text","text":"","annotations":[]});
            let text = "External answer";
            let mut sequence = 0;
            let mut emit = |event: &str, mut fields: Value| {
                fields["type"] = json!(event);
                fields["sequence_number"] = json!(sequence);
                sequence += 1;
                write!(socket, "event: {event}\ndata: {fields}\n\n").unwrap();
            };
            emit("response.created", json!({"response":response}));
            emit(
                "response.output_item.added",
                json!({"item":item,"output_index":0}),
            );
            emit(
                "response.content_part.added",
                json!({"item_id":"msg_1","part":part,"content_index":0,"output_index":0}),
            );
            emit(
                "response.output_text.delta",
                json!({"item_id":"msg_1","delta":text,"content_index":0,"output_index":0}),
            );
            emit(
                "response.output_text.done",
                json!({"item_id":"msg_1","text":text,"content_index":0,"output_index":0}),
            );
            part["text"] = json!(text);
            emit(
                "response.content_part.done",
                json!({"item_id":"msg_1","part":part,"content_index":0,"output_index":0}),
            );
            item["content"] = json!([part]);
            item["status"] = json!("completed");
            emit(
                "response.output_item.done",
                json!({"output_index":0,"item":item}),
            );
            response["output"] = json!([item]);
            response["status"] = json!("completed");
            emit("response.completed", json!({"response":response}));
        })
    }
}
