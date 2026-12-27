//! Sheprd's own `sheprd mcp servers`: what it says of each server's sign-in
//! and tools, and the changes that touch a credential, which it makes in
//! its Settings > MCP. Its command runs under Sheprd's signature, so the
//! Keychain answers it without asking the user.

pub(crate) use moonframe_providers::sheprd::find;
use {
    serde_json::Value,
    std::{collections::BTreeMap, path::Path, time::Duration},
};

/// How long Sheprd has to answer.
const WAIT: Duration = Duration::from_secs(5);
/// Most bytes of an answer read.
const MAX_OUTPUT: u64 = 1024 * 1024;

/// What Sheprd says of one server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Known {
    /// `enabled`, `disabled`, `sign-in required`, `approval required`.
    pub(crate) status: String,
    /// The tools a chat was last offered, when one was.
    pub(crate) tools: Option<usize>,
}

pub(crate) type Status = BTreeMap<String, Known>;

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
    moonframe_providers::sheprd::run(program, args, WAIT, MAX_OUTPUT)
}
