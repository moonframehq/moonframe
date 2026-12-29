//! A Model Context Protocol client over a program's stdin and stdout, a JSON
//! message a line. Its threads wait on the program; the provider never does.

use {
    serde_json::{Value, json},
    std::{
        io::{BufRead as _, BufReader, Read as _, Write as _},
        path::Path,
        process::{Child, Command, Stdio},
        sync::mpsc::{Receiver, Sender, channel},
        thread,
    },
};

/// The longest message read; a longer one ends the connection.
const LONGEST: u64 = 8 * 1024 * 1024;

pub(super) struct Client {
    child: Child,
    outgoing: Sender<Value>,
    incoming: Receiver<Value>,
    last: u64,
}

impl Client {
    /// Starts `program`; `wake` is called after each message from it, and
    /// once it ends.
    pub(super) fn start(
        program: &Path,
        args: &[String],
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let mut child = Command::new(program)
            .args(args)
            // One opened at login has a short `PATH`, without `node`.
            .env("PATH", moonframe::search_path())
            .current_dir(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("cannot start {}: {error}", program.display()))?;
        let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("the program has no pipes".to_owned());
        };
        let (outgoing, to_write) = channel::<Value>();
        thread::spawn(move || {
            for message in to_write {
                if writeln!(input, "{message}")
                    .and_then(|()| input.flush())
                    .is_err()
                {
                    return;
                }
            }
        });
        let (read, incoming) = channel();
        thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let mut line = Vec::new();
                match output.by_ref().take(LONGEST).read_until(b'\n', &mut line) {
                    Ok(1..) if line.ends_with(b"\n") => {},
                    _ => break,
                }
                let Ok(message) = serde_json::from_slice(&line) else {
                    continue;
                };
                if read.send(message).is_err() {
                    return;
                }
                wake();
            }
            // Dropped first, so the provider woken sees that it ended.
            drop(read);
            wake();
        });
        Ok(Self {
            child,
            outgoing,
            incoming,
            last: 0,
        })
    }

    /// Asks, and gives the id its answer will have.
    pub(super) fn ask(&mut self, method: &str, params: &Value) -> u64 {
        self.last += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": self.last, "method": method, "params": params }));
        self.last
    }

    pub(super) fn tell(&self, method: &str, params: &Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Answers a question from the server: only whether this end is there.
    pub(super) fn answer(&self, id: &Value, method: &str) {
        self.send(if method == "ping" {
            json!({ "jsonrpc": "2.0", "id": id, "result": {} })
        } else {
            let error = json!({ "code": -32601, "message": "not supported" });
            json!({ "jsonrpc": "2.0", "id": id, "error": error })
        });
    }

    /// The next message, if one came; an error once the program ended.
    pub(super) fn next(&self) -> Result<Option<Value>, ()> {
        use std::sync::mpsc::TryRecvError;
        match self.incoming.try_recv() {
            Ok(message) => Ok(Some(message)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        }
    }

    fn send(&self, message: Value) {
        // Fails once the program ended, which `next` tells.
        let _ = self.outgoing.send(message);
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
