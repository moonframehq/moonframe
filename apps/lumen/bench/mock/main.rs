//! Single-client, loopback-only Responses and Messages fixture for stream.py.
// keep-sorted start
mod script;
#[cfg(test)]
mod tests;
// keep-sorted end

use std::{
    env,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    time::Duration,
};

use rustix::{
    event::{PollFd, PollFlags, poll},
    time::{ClockId, Timespec, clock_gettime},
};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Value, json};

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
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: Value,
}

impl Request {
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

fn request(reader: &mut impl BufRead, route: &str, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
    let mut probe = false;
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
            if path != Some(route) || !matches!(method, Some("POST" | "GET")) {
                return Err(io::Error::other("unexpected HTTP route"));
            }
            // OpenCode probes for a WebSocket before falling back to POST.
            probe = method == Some("GET");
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
    if probe {
        return Ok(None);
    }
    let arrived = now();
    let len = len
        .filter(|n| *n <= 8 * 1024 * 1024)
        .ok_or_else(|| io::Error::other("missing or excessive body length"))?;
    buf.resize(len, 0);
    reader.read_exact(buf)?;
    Ok(Some(arrived))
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
    tail_ns: u64,
    size: usize,
    tools: usize,
}

struct Server {
    claude: bool,
    codex: bool,
    gated: bool,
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
        let Some(arrived) = request(&mut BufReader::new(&socket), route, &mut self.buf)? else {
            return socket.write_all(b"HTTP/1.0 501 Not Implemented\r\nContent-Length: 0\r\n\r\n");
        };
        let req: Request = serde_json::from_slice(&self.buf)?;
        let stats = &mut self.stats;
        if req.validate(&self.turns, stats.index, self.codex)? {
            stats.titles += 1;
            socket.write_all(&self.title.first)?;
            return socket.write_all(&self.title.tail);
        }
        let turn = &self.turns[stats.index];
        socket.write_all(&turn.first)?;
        let first_ns = now() - accepted;
        if self.gated {
            release()?;
        }
        let released = now();
        socket.write_all(&turn.tail)?;
        stats.tail_ns = now() - released;
        stats.first_ns = first_ns;
        stats.arrived = arrived;
        stats.size = self.buf.len();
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
            "tools":s.tools,"first_ns":s.first_ns,"tail_ns":s.tail_ns})
        );
        Ok(true)
    }
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let gated = args.last().is_some_and(|s| s == "--gated");
    let app = args.first().map(String::as_str).unwrap_or("lm");
    let count = args
        .get(1)
        .map_or(Ok(3), |s| s.parse::<usize>())
        .map_err(io::Error::other)?;
    if !(1..=999).contains(&count)
        || args.len() > 2 + usize::from(gated)
        || !matches!(
            app,
            "lm" | "pi" | "pi-bolt" | "codex" | "opencode" | "claude"
        )
    {
        return Err(io::Error::other("usage: lm-mock [APP [TURNS [--gated]]]"));
    }
    let claude = app == "claude";
    let mut server = Server {
        claude,
        codex: app == "codex",
        gated,
        turns: (1..=count).map(|n| Turn::new(n, claude)).collect(),
        title: Turn::new(0, false),
        stats: Stats::default(),
        buf: Vec::with_capacity(65536),
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    if !gated {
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
    println!("{}", json!({"port":port,"script":script}));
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
