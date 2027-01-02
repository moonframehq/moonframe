//! Benchmark-only client for the local stream.py fixture. No credentials or tools.
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpStream},
    sync::mpsc::{SyncSender, sync_channel},
    thread,
    time::Duration,
};

use serde_json::{Value, json};

use super::Message;

pub(super) struct Client {
    requests: SyncSender<String>,
    turns: Vec<(String, String)>,
    busy: bool,
}

impl Client {
    pub(super) fn new(port: u16, events: SyncSender<Message>) -> Self {
        let (requests, rx) = sync_channel::<String>(1);
        thread::spawn(move || {
            let mut history = Vec::new();
            for prompt in rx {
                history.push(json!({"role":"user", "content":prompt}));
                let result = stream(port, &history, &events).map(|reply| {
                    history.push(json!({"role":"assistant", "content":reply}));
                    None
                });
                let failed = result.is_err();
                if events.send(Message::Fixture(result)).is_err() || failed {
                    break;
                }
            }
        });
        Self {
            requests,
            turns: Vec::new(),
            busy: false,
        }
    }

    pub(super) fn submit(&mut self, draft: &mut String) -> io::Result<()> {
        // Never transmit arbitrary input, even in an explicitly enabled benchmark.
        if self.busy || *draft != format!("Review example {:03}", self.turns.len() + 1) {
            return Err(io::Error::other("expected the next scripted prompt"));
        }
        self.requests
            .try_send(draft.clone())
            .map_err(io::Error::other)?;
        self.turns.push((std::mem::take(draft), String::new()));
        self.busy = true;
        Ok(())
    }

    pub(super) fn receive(&mut self, delta: Option<String>) -> bool {
        let Some(text) = delta else {
            self.busy = false;
            return false;
        };
        self.turns.last_mut().unwrap().1.push_str(&text);
        true
    }

    pub(super) fn lines(&self) -> impl Iterator<Item = (bool, &str)> {
        self.turns.iter().rev().flat_map(|(prompt, reply)| {
            reply
                .lines()
                .rev()
                .map(|line| (false, line))
                .chain([(true, prompt.as_str())])
        })
    }
}

// The test server uses HTTP/1.0 with one data line per SSE event.
fn stream(port: u16, history: &[Value], events: &SyncSender<Message>) -> io::Result<String> {
    let timeout = Duration::from_secs(8);
    let mut conn = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), timeout)?;
    conn.set_read_timeout(Some(timeout))?;
    conn.set_write_timeout(Some(timeout))?;
    let body = json!({"model":"gpt-5.4", "input":history, "stream":true}).to_string();
    write!(
        conn,
        "POST /v1/responses HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    decode(BufReader::new(conn.take(65536)), |text| {
        events
            .send(Message::Fixture(Ok(Some(text))))
            .map_err(io::Error::other)
    })
}

fn decode(
    reader: impl BufRead,
    mut push: impl FnMut(String) -> io::Result<()>,
) -> io::Result<String> {
    let mut lines = reader.lines();
    if !lines
        .next()
        .transpose()?
        .is_some_and(|s| s.starts_with("HTTP/1.0 200 "))
    {
        return Err(io::Error::other("fixture request failed"));
    }
    for line in lines.by_ref() {
        if line?.is_empty() {
            break;
        }
    }
    let mut reply = String::new();
    for line in lines {
        let line = line?;
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let event: Value = serde_json::from_str(data)?;
        match event["type"].as_str() {
            Some("response.output_text.delta") => {
                let text = event["delta"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("missing delta"))?;
                if text.chars().any(|c| c.is_control() && c != '\n') {
                    return Err(io::Error::other("unexpected control character"));
                }
                reply.push_str(text);
                push(text.to_owned())?;
            },
            Some("response.completed") if !reply.is_empty() => return Ok(reply),
            _ => {},
        }
    }
    Err(io::Error::other("incomplete fixture response"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_and_requires_completion() {
        let prefix = "HTTP/1.0 200 OK\r\n\r\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"first\"}\n\n";
        let mut parts = vec![];
        assert!(
            decode(prefix.as_bytes(), |text| {
                parts.push(text);
                Ok(())
            })
            .is_err()
        );
        assert_eq!(parts, ["first"]);
        let full = format!(
            "{prefix}data: {{\"type\":\"response.output_text.delta\",\"delta\":\"last\"}}\n\ndata: {{\"type\":\"response.completed\"}}\n"
        );
        assert_eq!(decode(full.as_bytes(), |_| Ok(())).unwrap(), "firstlast");
    }
}
