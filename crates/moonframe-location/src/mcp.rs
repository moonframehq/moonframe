//! `moonframe mcp location`: a Model Context Protocol server over stdio
//! with one tool, `user_location`, answered by the app at the socket.

use {
    serde_json::{Value, json},
    std::{
        io::{BufRead, Write},
        path::Path,
    },
};

const PROTOCOL: &str = "2025-06-18";
const TOOL: &str = "user_location";

/// Serves requests from `input` until it ends, asking the app at `socket`.
pub fn serve(socket: &Path, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        if let Some(answer) = answer(&line?, || ask(socket)) {
            writeln!(output, "{answer}")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// The answer to one line, `None` for a notification.
fn answer(line: &str, ask: impl FnOnce() -> Result<String, String>) -> Option<Value> {
    if line.trim().is_empty() {
        return None;
    }
    let error = |id: Value, code: i64, message: &str| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } });
    let request: Value = match serde_json::from_str(line) {
        Ok(request) => request,
        Err(problem) => return Some(error(Value::Null, -32700, &problem.to_string())),
    };
    let id = request.get("id").cloned()?;
    let params = &request["params"];
    let result = match request["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "moonframe-location", "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": [{
            "name": TOOL,
            "description": "Where the user is now: latitude, longitude, and how far off it may be. Call it when where they are changes what you show or say (a trip from here, places nearby, the weather), not otherwise. The first time, macOS asks the user; they may take a while, or say no.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        }] }),
        "tools/call" if params["name"] == TOOL => {
            let (text, failed) = match ask() {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
        },
        other => return Some(error(id, -32601, &format!("no `{other}` of that name"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Asks the app at `socket` for one position, in words for the agent.
#[cfg(unix)]
pub(crate) fn ask(socket: &Path) -> Result<String, String> {
    let mut line = String::new();
    std::os::unix::net::UnixStream::connect(socket)
        .and_then(|stream| std::io::BufReader::new(stream).read_line(&mut line))
        .map_err(|_| "the app is not open, so it can't say where the user is".to_owned())?;
    let answer: Value =
        serde_json::from_str(&line).map_err(|_| "the app gave no answer".to_owned())?;
    match (answer["lat"].as_f64(), answer["lon"].as_f64()) {
        (Some(lat), Some(lon)) => Ok(format!(
            "The user is at {lat}, {lon} (within {:.0} m).",
            answer["meters"].as_f64().unwrap_or_default()
        )),
        _ => Err(answer["error"].as_str().unwrap_or("not found").to_owned()),
    }
}

#[cfg(not(unix))]
pub(crate) fn ask(_socket: &Path) -> Result<String, String> {
    Err("only macOS tells where the computer is so far".to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn it_lists_and_calls_its_one_tool() {
        let ask = |line: Value, said: Result<&str, &str>| {
            answer(&line.to_string(), || {
                said.map(str::to_owned).map_err(str::to_owned)
            })
        };
        let listed = ask(json!({ "id": 1, "method": "tools/list" }), Err("unasked")).unwrap();
        assert_eq!(listed["result"]["tools"][0]["name"], TOOL);
        let call = json!({ "id": 2, "method": "tools/call", "params": { "name": TOOL } });
        let found = ask(call.clone(), Ok("here")).unwrap();
        assert_eq!(found["result"]["content"][0]["text"], "here");
        assert_eq!(found["result"]["isError"], false);
        assert_eq!(ask(call, Err("no")).unwrap()["result"]["isError"], true);
        let other = json!({ "id": 3, "method": "tools/call", "params": { "name": "x" } });
        assert!(ask(other, Ok("")).unwrap().get("error").is_some());
        let note = json!({ "method": "notifications/initialized" });
        assert!(ask(note, Ok("")).is_none());
    }
}
