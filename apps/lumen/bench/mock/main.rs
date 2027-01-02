//! Single-client, loopback-only Responses and Messages fixture for stream.py and harness.py.
// keep-sorted start
mod script;
#[cfg(test)]
mod tests;
// keep-sorted end

use std::{
    env,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    time::{Duration, Instant},
};

use {
    rustix::{
        event::{PollFd, PollFlags, poll},
        time::{ClockId, Timespec, clock_gettime},
    },
    serde::{Deserialize, de::IgnoredAny},
    serde_json::{Value, json},
};

use script::{MODEL, Turn};

fn now() -> u64 {
    let t = clock_gettime(ClockId::Monotonic);
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

#[derive(Deserialize)]
struct Request {
    model: String,
    stream: bool,
    #[serde(default)]
    tools: Vec<IgnoredAny>,
    #[serde(alias = "messages")]
    input: Vec<Message>,
}

#[derive(Deserialize)]
struct Message {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    call_id: String,
    #[serde(default)]
    output: Value,
    #[serde(default)]
    content: Value,
}

impl Request {
    fn verify_read(&self, n: usize) -> io::Result<()> {
        let id = format!("call_{n}");
        let marker = format!("LUMEN_FILE_{n:03}_VERIFIED");
        let mut outputs = self
            .input
            .iter()
            .filter(|m| m.kind == "function_call_output" && m.call_id == id);
        let valid = outputs.next().is_some_and(|m| match &m.output {
            Value::String(text) => text.contains(&marker),
            Value::Array(parts) => parts.iter().any(|part| {
                part["type"] == "input_text"
                    && part["text"]
                        .as_str()
                        .is_some_and(|text| text.contains(&marker))
            }),
            _ => false,
        });
        if !valid || outputs.next().is_some() {
            return Err(io::Error::other("missing or mismatched file read result"));
        }
        Ok(())
    }

    fn validate(&self, turns: &[Turn], index: usize, codex: bool) -> io::Result<bool> {
        if self.model != MODEL || !self.stream {
            return Err(io::Error::other("wrong model or non-streaming request"));
        }
        let mut expected = turns
            .iter()
            .take(index + 1)
            .flat_map(|t| [("user", &t.prompt), ("assistant", &t.answer)])
            .take(2 * index + 1);
        for message in &self.input {
            let role = message.role.as_str();
            if !matches!(role, "user" | "assistant") {
                continue;
            }
            let blocks = message
                .content
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(&message.content));
            for block in blocks {
                let Some(text) = block.as_str().or_else(|| block.get("text")?.as_str()) else {
                    continue;
                };
                // Copilot timestamps each prompt, including those replayed as history.
                let text = if role == "user" && text.starts_with("<current_datetime>") {
                    text.split_once("</current_datetime>")
                        .map_or(text, |(_, prompt)| prompt.trim_start())
                } else {
                    text
                };
                // ACP can prefix the user message with the host context note.
                let text = if role == "user" && text.starts_with("<sheprd ") {
                    text.split_once("</sheprd>")
                        .map_or(text, |(_, prompt)| prompt.trim_start())
                } else {
                    text
                };
                if codex
                    && self.tools.is_empty()
                    && text.contains("User prompt:")
                    && text.to_ascii_lowercase().contains("title")
                {
                    return Ok(true);
                }
                if !text.starts_with("Review example ")
                    && !(text
                        .as_bytes()
                        .get(..8)
                        .is_some_and(|m| m.iter().all(u8::is_ascii_uppercase))
                        && text[8..].starts_with(" checked"))
                {
                    continue;
                }
                if expected.next().is_none_or(|(r, s)| role != r || text != s) {
                    return Err(io::Error::other("unexpected scripted history"));
                }
            }
        }
        if index >= turns.len() || expected.next().is_some() {
            return Err(io::Error::other("extra request or missing history"));
        }
        Ok(false)
    }
}

enum RequestKind {
    // keep-sorted start
    Models,
    Post(u64),
    Probe,
    // keep-sorted end
}

fn request(reader: &mut impl BufRead, route: &str, buf: &mut Vec<u8>) -> io::Result<RequestKind> {
    let mut get = None;
    let mut header = String::new();
    let mut len = None;
    let mut budget = 65536;
    loop {
        header.clear();
        let n = reader.by_ref().take(budget).read_line(&mut header)?;
        if n == 0 || !header.ends_with("\r\n") {
            return Err(io::Error::other("bad HTTP headers"));
        }
        if header == "\r\n" {
            break;
        }
        if budget == 65536 {
            let mut words = header.split_ascii_whitespace();
            let method = words.next();
            let path = words.next().and_then(|p| p.split('?').next());
            get = match (method, path) {
                (Some("GET"), Some("/v1/models")) => Some(RequestKind::Models),
                // OpenCode probes for a WebSocket before falling back to POST.
                (Some("GET"), Some(p)) if p == route => Some(RequestKind::Probe),
                (Some("POST"), Some(p)) if p == route => None,
                _ => return Err(io::Error::other("unexpected HTTP route")),
            };
        } else if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("Content-Length") && len.is_none() {
                len = Some(value.trim().parse::<usize>().map_err(io::Error::other)?);
            } else if name.eq_ignore_ascii_case("Content-Length")
                || name.eq_ignore_ascii_case("Transfer-Encoding")
            {
                return Err(io::Error::other("invalid request framing"));
            }
        }
        budget -= n as u64;
    }
    if let Some(kind) = get {
        return Ok(kind);
    }
    let arrived = now();
    let len = len
        .filter(|n| *n <= 8 * 1024 * 1024)
        .ok_or_else(|| io::Error::other("missing or excessive body length"))?;
    buf.resize(len, 0);
    reader.read_exact(buf)?;
    Ok(RequestKind::Post(arrived))
}

fn release() -> io::Result<()> {
    let mut input = io::stdin();
    let timeout = Timespec {
        tv_sec: 6,
        tv_nsec: 0,
    };
    if poll(&mut [PollFd::new(&input, PollFlags::IN)], Some(&timeout))? == 0 {
        return Err(io::Error::other(
            "first fragment never reached the terminal",
        ));
    }
    let mut byte = [0];
    input.read_exact(&mut byte)?;
    if byte[0] != b'R' {
        return Err(io::Error::other("expected release"));
    }
    Ok(())
}

#[derive(Default)]
struct Stats {
    index: usize,
    titles: usize,
    arrived: u64,
    first_ns: u64,
    span_ns: u64,
    send_ns: u64,
    tail_ns: u64,
    size: usize,
    tools: usize,
    reads: usize,
}

#[derive(Clone, Copy)]
enum Mode {
    // keep-sorted start
    Burst,
    Gated,
    Immediate,
    Paced(Duration),
    // keep-sorted end
}

struct Server {
    calls: Vec<Vec<u8>>,
    pending: Option<(u64, u64, usize)>,
    claude: bool,
    codex: bool,
    mode: Mode,
    turns: Vec<Turn>,
    title: Turn,
    stats: Stats,
    buf: Vec<u8>,
}

impl Server {
    fn serve(&mut self, mut socket: TcpStream) -> io::Result<()> {
        let accepted = now();
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(6)))?;
        socket.set_write_timeout(Some(Duration::from_secs(6)))?;
        let route = if self.claude {
            "/v1/messages"
        } else {
            "/v1/responses"
        };
        let arrived = match request(&mut BufReader::new(&socket), route, &mut self.buf)? {
            RequestKind::Post(arrived) => arrived,
            RequestKind::Models => {
                let models = json!({"data":[{"id":MODEL}]}).to_string();
                return write!(
                    socket,
                    "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{models}",
                    models.len()
                );
            },
            RequestKind::Probe => {
                return socket
                    .write_all(b"HTTP/1.0 501 Not Implemented\r\nContent-Length: 0\r\n\r\n");
            },
        };
        let req: Request = serde_json::from_slice(&self.buf)?;
        let stats = &mut self.stats;
        if req.validate(&self.turns, stats.index, self.codex)? {
            stats.titles += 1;
            socket.write_all(&self.title.first)?;
            return socket.write_all(&self.title.tail);
        }
        stats.reads = 0;
        let mut first_request = (arrived, 0, 0);
        if let Some(call) = self.calls.get(stats.index) {
            if let Some(first) = self.pending.take() {
                req.verify_read(stats.index + 1)?;
                stats.reads = 1;
                first_request = first;
            } else {
                socket.write_all(call)?;
                self.pending = Some((arrived, now() - accepted, self.buf.len()));
                return Ok(());
            }
        }
        let turn = &self.turns[stats.index];
        stats.send_ns = now();
        socket.write_all(&turn.first)?;
        let first_ns = now() - accepted;
        match self.mode {
            Mode::Gated => release()?,
            Mode::Paced(interval) => {
                let mut deadline = Instant::now();
                for bytes in &turn.middle {
                    deadline += interval;
                    std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                    socket.write_all(bytes)?;
                }
                deadline += interval;
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            },
            Mode::Burst | Mode::Immediate => {},
        }
        let released = now();
        socket.write_all(&turn.tail)?;
        let done = now();
        stats.tail_ns = done - released;
        stats.span_ns = done - accepted - first_ns;
        stats.first_ns = first_ns + first_request.1;
        stats.arrived = first_request.0;
        stats.size = self.buf.len() + first_request.2;
        stats.tools = req.tools.len();
        stats.index += 1;
        Ok(())
    }

    fn control(&self) -> io::Result<bool> {
        let mut cmd = [0];
        if io::stdin().read(&mut cmd)? == 0 || cmd[0] == b'Q' {
            return Ok(false);
        }
        if cmd[0] != b'S' {
            return Err(io::Error::other("unexpected control byte"));
        }
        let s = &self.stats;
        println!(
            "{}",
            json!({"turn":s.index,"titles":s.titles,"arrived":s.arrived,"bytes":s.size,
            "tools":s.tools,"reads":s.reads,"first_ns":s.first_ns,"tail_ns":s.tail_ns,"span_ns":s.span_ns,"send_ns":s.send_ns})
        );
        Ok(true)
    }
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let controlled = args.last().is_some_and(|s| s == "--control");
    let options = &args[..args.len() - usize::from(controlled)];
    let mode = match options.get(2..).unwrap_or_default() {
        [] => Mode::Immediate,
        [flag] if flag == "--gated" => Mode::Gated,
        [flag] if flag == "--burst" || flag == "--read-file" => Mode::Burst,
        [flag, ms] if flag == "--paced-ms" => {
            let delay = ms.parse::<u64>().map_err(io::Error::other)?;
            if !(1..=1000).contains(&delay) {
                return Err(io::Error::other("expected 1 to 1000 ms per fragment"));
            }
            Mode::Paced(Duration::from_millis(delay))
        },
        _ => {
            return Err(io::Error::other(
                "expected --gated, --burst or --paced-ms N",
            ));
        },
    };
    let app = args.first().map(String::as_str).unwrap_or("lm");
    let count = args
        .get(1)
        .map_or(Ok(3), |s| s.parse::<usize>())
        .map_err(io::Error::other)?;
    if !(1..=999).contains(&count)
        || !matches!(
            app,
            "lm" | "lumen" | "fx" | "pi" | "pi-bolt" | "codex" | "opencode" | "claude" | "copilot"
        )
    {
        return Err(io::Error::other(
            "usage: lm-mock [APP [TURNS [--gated | --burst | --read-file | --paced-ms N] [--control]]]",
        ));
    }
    let claude = app == "claude";
    let calls = if args.get(2).is_some_and(|flag| flag == "--read-file") {
        let name = match app {
            "pi" | "pi-bolt" => "read",
            "lumen" => "read_file",
            "copilot" => "view",
            _ => return Err(io::Error::other("unsupported file-read client")),
        };
        (1..=count).map(|n| script::read_call(n, name)).collect()
    } else {
        vec![]
    };
    let mut server = Server {
        calls,
        pending: None,
        claude,
        codex: app == "codex",
        mode,
        turns: (1..=count)
            .map(|n| {
                let mut turn = Turn::build(n, claude, matches!(mode, Mode::Burst | Mode::Paced(_)));
                if matches!(mode, Mode::Burst) {
                    for bytes in turn.middle.drain(..) {
                        turn.first.extend_from_slice(&bytes);
                    }
                    turn.first.append(&mut turn.tail);
                }
                turn
            })
            .collect(),
        title: Turn::new(0, false),
        stats: Stats::default(),
        buf: Vec::with_capacity(65536),
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    if !controlled && !matches!(mode, Mode::Gated) {
        println!("http://127.0.0.1:{port}/v1");
        while server.stats.index < count {
            server.serve(listener.accept()?.0)?;
        }
        return Ok(());
    }
    let script: Vec<_> = server
        .turns
        .iter()
        .map(|t| (&t.prompt, &t.markers[0], &t.markers[1]))
        .collect();
    let answers: Vec<_> = server.turns.iter().map(|t| &t.answer).collect();
    println!("{}", json!({"port":port,"script":script,"answers":answers}));
    let input = io::stdin();
    let mut fds = [
        PollFd::new(&listener, PollFlags::IN),
        PollFd::new(&input, PollFlags::IN),
    ];
    loop {
        poll(&mut fds, None)?;
        if !fds[0].revents().is_empty() {
            server.serve(listener.accept()?.0)?;
        } else if !server.control()? {
            return Ok(());
        }
    }
}
