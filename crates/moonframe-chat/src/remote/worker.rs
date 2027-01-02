//! One fixed MCP target on the chat host. It needs no connection to Simple.
use {herdr_chat_protocol::Agent, serde_json::json, sheprd_client::shell_quote};

#[derive(Clone, Debug)]
pub(crate) struct Worker(String);

impl Worker {
    pub(crate) fn parse(id: &str) -> Result<Self, &'static str> {
        if id.len() > 64
            || !id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err(
                "Worker IDs must start with a letter or digit and use 1–64 ASCII letters, digits, hyphens or underscores.",
            );
        }
        Ok(Self(id.to_owned()))
    }

    pub(crate) fn id(&self) -> &str {
        &self.0
    }

    pub(crate) fn supports(agent: &str) -> Result<(), &'static str> {
        match agent.parse::<Agent>() {
            Ok(Agent::Pi) | Err(_) => Err("Choose an agent that supports worker tools."),
            Ok(_) => Ok(()),
        }
    }

    /// A clean EOF checks the host's target configuration without dispatching
    /// an operation. Keep the desktop servers already in "$@".
    pub(super) fn offer(&self) -> String {
        let server = json!({
            "name": "simple-worker", "command": "simple-worker-host",
            "args": ["mcp", "--target", self.id()], "env": [],
        });
        format!(
            r#"help="$("$program" --help </dev/null 2>/dev/null)" &&
printf '%s\n' "$help" | grep -Eq '^[[:space:]]*--mcp-server([[:space:]]|$)' || {{
  echo 'This chat program does not support --mcp-server for workers.' >&2
  exit 1
}}
command -v simple-worker-host >/dev/null 2>&1 || {{
  echo 'simple-worker-host is missing from the chat host PATH.' >&2
  exit 1
}}
simple-worker-host mcp --target {target} </dev/null >/dev/null || {{
  echo 'Cannot open this worker. Check the target ID and configuration on the chat host.' >&2
  exit 1
}}
set -- "$@" --mcp-server {spec}
"#,
            target = shell_quote(self.id()),
            spec = shell_quote(&server.to_string())
        )
    }
}
