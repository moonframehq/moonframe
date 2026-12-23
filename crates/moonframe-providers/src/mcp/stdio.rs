//! A Model Context Protocol server over stdio: the few requests a server
//! of tools answers, a line each.

use {
    serde_json::{Value, json},
    std::io::{BufRead, Write},
};

const PROTOCOL: &str = "2025-06-18";

/// A server's name and its tools, as `tools/list` lists them.
pub struct Server<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub tools: Value,
}

impl Server<'_> {
    /// Serves requests from `input` until it ends; `call` runs a tool by
    /// its name and arguments, and says what it found or what went wrong.
    pub fn serve(
        &self,
        input: impl BufRead,
        mut output: impl Write,
        call: impl Fn(&str, &Value) -> Result<String, String>,
    ) -> std::io::Result<()> {
        for line in input.lines() {
            if let Some(answer) = self.answer(&line?, &call) {
                writeln!(output, "{answer}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// The answer to one line, `None` for a notification.
    fn answer(
        &self,
        line: &str,
        call: &impl Fn(&str, &Value) -> Result<String, String>,
    ) -> Option<Value> {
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
        let tool = params["name"].as_str().unwrap_or_default();
        let result = match request["method"].as_str().unwrap_or_default() {
            "initialize" => json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": self.name, "version": self.version },
            }),
            "ping" => json!({}),
            "tools/list" => json!({ "tools": self.tools }),
            "tools/call" if self.has(tool) => {
                let (text, failed) = match call(tool, &params["arguments"]) {
                    Ok(text) => (text, false),
                    Err(text) => (text, true),
                };
                json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
            },
            other => return Some(error(id, -32601, &format!("no `{other}` of that name"))),
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    fn has(&self, tool: &str) -> bool {
        self.tools
            .as_array()
            .is_some_and(|tools| tools.iter().any(|one| one["name"] == tool))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn it_lists_and_calls_its_tools() {
        let server = Server {
            name: "s",
            version: "1",
            tools: json!([{ "name": "say" }]),
        };
        let ask = |line: Value| {
            server.answer(&line.to_string(), &|tool, args| {
                assert_eq!(tool, "say");
                args["word"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "no word".to_owned())
            })
        };
        let listed = ask(json!({ "id": 1, "method": "tools/list" })).unwrap();
        assert_eq!(listed["result"]["tools"][0]["name"], "say");
        let call = |args: Value| {
            let params = json!({ "name": "say", "arguments": args });
            ask(json!({ "id": 2, "method": "tools/call", "params": params })).unwrap()
        };
        let said = call(json!({ "word": "hi" }));
        assert_eq!(said["result"]["content"][0]["text"], "hi");
        assert_eq!(said["result"]["isError"], false);
        assert_eq!(call(json!({}))["result"]["isError"], true);
        let other = json!({ "id": 3, "method": "tools/call", "params": { "name": "x" } });
        assert!(ask(other).unwrap().get("error").is_some());
        assert!(ask(json!({ "method": "notifications/initialized" })).is_none());
    }
}
