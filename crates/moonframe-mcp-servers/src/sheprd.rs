//! Sheprd's own `sheprd mcp servers`: what it says of each server's sign-in
//! and tools, and the changes that touch a credential, which it makes in
//! its Settings > MCP. Its command runs under Sheprd's signature, so the
//! Keychain answers it without asking the user.

use {
    serde_json::Value,
    std::{
        collections::BTreeMap,
        io::Read as _,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    },
};

/// How long Sheprd has to answer.
const WAIT: Duration = Duration::from_secs(5);
/// Most bytes of an answer read.
const MAX_OUTPUT: u64 = 1024 * 1024;

/// Where Sheprd installs it, after the search path.
const BUNDLED: &str = "Applications/Sheprd.app/Contents/MacOS/sheprd";

/// What Sheprd says of one server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Known {
    /// `enabled`, `disabled`, `sign-in required`, `approval required`.
    pub(crate) status: String,
    /// The tools a chat was last offered, when one was.
    pub(crate) tools: Option<usize>,
}

pub(crate) type Status = BTreeMap<String, Known>;

pub(crate) fn find() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    moonframe_providers::program::find("sheprd", &path).or_else(|| {
        if cfg!(windows) {
            return moonframe_providers::program::sheprd("sheprd");
        }
        let home = moonframe_providers::program::home();
        [Some(PathBuf::from("/")), home]
            .into_iter()
            .flatten()
            .map(|root| root.join(BUNDLED))
            .find(|candidate| candidate.is_file())
    })
}

/// `sheprd mcp servers list --json`, by name.
pub(crate) fn status(program: &Path) -> Result<Status, String> {
    let output = run(program, &["mcp", "servers", "list", "--json"])?;
    parse(&output)
}

pub(crate) fn parse(output: &str) -> Result<Status, String> {
    let rows: Vec<Value> =
        serde_json::from_str(output).map_err(|error| format!("sheprd's answer: {error}"))?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let name = row.get("name")?.as_str()?.to_owned();
            let status = row.get("status")?.as_str()?.to_owned();
            let tools = row
                .get("inventory")
                .and_then(Value::as_array)
                .and_then(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.get("tools")?.as_array().map(Vec::len))
                        .max()
                });
            Some((name, Known { status, tools }))
        })
        .collect())
}

/// `sheprd mcp servers <operation> <name>`: Sheprd shows it in Settings >
/// MCP, signing in at once where it can.
pub(crate) fn review(program: &Path, operation: &str, name: &str) -> Result<(), String> {
    run(program, &["mcp", "servers", operation, name]).map(drop)
}

fn run(program: &Path, args: &[&str]) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start sheprd: {error}"))?;
    // Read as it writes, so a long answer never fills the pipe and waits.
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        thread::spawn(move || {
            let mut text = String::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(MAX_OUTPUT).read_to_string(&mut text);
            }
            text
        })
    };
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as _));
    let deadline = Instant::now() + WAIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("sheprd did not answer in time".to_owned());
            },
        }
    };
    let stdout = stdout.join().unwrap_or_default();
    if status.success() {
        return Ok(stdout);
    }
    let stderr = stderr.join().unwrap_or_default();
    let why = stderr.lines().map(str::trim).find(|line| !line.is_empty());
    Err(match why {
        Some(why) => format!("sheprd: {why}"),
        None => format!("sheprd refused ({status}); is Sheprd open?"),
    })
}
