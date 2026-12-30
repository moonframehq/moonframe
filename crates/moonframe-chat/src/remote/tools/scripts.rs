//! The two scripts of these tools: the server beside the agent (`serve.sh`)
//! and this app's end of it (`line.sh`). Both keep to the chat's own folder.

use {
    super::{super::scripts::Place, call},
    moonframe_providers::mcp::elsewhere,
    serde_json::json,
    sheprd_client::shell_quote,
};

/// The server's name, which prefixes its tools' in an agent's questions.
const SERVER: &str = "their-computer";
const SERVE: &str = include_str!("serve.sh");
const LINE: &str = include_str!("line.sh");

/// Shell lines that put the server in the folder `$base` and set the arguments
/// of the chat program, `$@`, so that its agent gets it; and what `gave` then
/// is, for [`gave`]. `plugins` are the tools of plugins it gets too. `None`
/// until the chat's folder is known.
pub(in crate::remote) fn offer(place: &Place, plugins: Vec<elsewhere::Tool>) -> Option<String> {
    let base = place.base()?;
    let server = json!({
        "name": SERVER, "command": "/bin/sh", "args": [format!("{base}/tools/serve.sh")], "env": [],
    });
    Some(format!(
        "mkdir -p \"$base/tools\" || exit 1
cat >\"$base/tools/serve.sh\" <<'MOONFRAME_END'
{SERVE}MOONFRAME_END
printf '%s\\n' {tools} >\"$base/tools/tools.json\"
case \"$(\"$program\" --help 2>/dev/null </dev/null)\" in
  *--mcp-server*) set -- --mcp-server {server}; gave=gave;;
esac
",
        tools = shell_quote(&call::tools(plugins).to_string()),
        server = shell_quote(&server.to_string()),
    ))
}

/// Whether a start whose script [`offer`]ed them said that the agent got them.
pub(in crate::remote) fn gave(said: &[u8]) -> bool {
    said.split(|byte| *byte == b'\n')
        .any(|line| line == b"gave")
}

/// This app's end, which says `mark` once it listens.
pub(super) fn line(place: &Place, mark: &str) -> String {
    format!("{}mark={}\n{LINE}", place.lines(), shell_quote(mark))
}
