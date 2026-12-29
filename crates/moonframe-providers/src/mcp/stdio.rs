//! A Model Context Protocol server over stdio: the few requests a server
//! of tools answers, a line each.

use {
    serde_json::{Value, json},
    std::io::{BufRead, Write},
};

const PROTOCOL: &str = "2025-06-18";
/// Where Claude Code puts the id its chat knows a tool call by.
const CALL: &str = "claudecode/toolUseId";

/// A server's name and its tools, as `tools/list` lists them.
pub struct Server<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub tools: Value,
}

/// What a tool answers: text, and a picture beside it where it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub text: String,
    /// A PNG, in base64.
    pub png: Option<String>,
}

impl From<String> for Told {
    fn from(text: String) -> Self {
        Self { text, png: None }
    }
}

impl Told {
    fn content(self) -> Value {
        let text = json!({ "type": "text", "text": self.text });
        match self.png {
            Some(png) => json!([text, { "type": "image", "data": png, "mimeType": "image/png" }]),
            None => json!([text]),
        }
    }
}

impl Server<'_> {
    /// Serves requests from `input` until it ends; `call` runs a tool by
    /// its name and arguments, and says what it found or what went wrong.
    pub fn serve<T: Into<Told>>(
        &self,
        input: impl BufRead,
        output: impl Write,
        call: impl Fn(&str, &Value) -> Result<T, String>,
    ) -> std::io::Result<()> {
        self.serve_calls(input, output, |tool, args, _| call(tool, args))
    }

    /// As [`Self::serve`], and `call` is also told the id the agent's chat
    /// knows the call by, from an agent that says (see [`super::caller`]).
    pub fn serve_calls<T: Into<Told>>(
        &self,
        input: impl BufRead,
        mut output: impl Write,
        call: impl Fn(&str, &Value, Option<&str>) -> Result<T, String>,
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
    pub fn answer<T: Into<Told>>(
        &self,
        line: &str,
        call: &impl Fn(&str, &Value, Option<&str>) -> Result<T, String>,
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
                let (told, failed) =
                    match call(tool, &params["arguments"], params["_meta"][CALL].as_str()) {
                        Ok(told) => (told.into(), false),
                        Err(text) => (text.into(), true),
                    };
                json!({ "content": told.content(), "isError": failed })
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
            server.answer(&line.to_string(), &|tool, args, _| {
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

    #[test]
    fn a_picture_goes_beside_the_text() {
        let server = Server {
            name: "s",
            version: "1",
            tools: json!([{ "name": "look" }]),
        };
        let line = json!({ "id": 1, "method": "tools/call", "params": { "name": "look" } });
        let said = server.answer(&line.to_string(), &|_, _, _| {
            Ok(Told {
                text: "The page.".to_owned(),
                png: Some("iVBOR".to_owned()),
            })
        });
        let content = &said.unwrap()["result"]["content"];
        assert_eq!(content[0]["text"], "The page.");
        assert_eq!(content[1]["type"], "image");
        assert_eq!(content[1]["data"], "iVBOR");
    }

    #[test]
    fn a_tool_is_told_which_call_it_is_from_an_agent_that_says() {
        let server = Server {
            name: "s",
            version: "1",
            tools: json!([{ "name": "say" }]),
        };
        let said = |meta: Value| {
            let params = json!({ "name": "say", "_meta": meta });
            let line = json!({ "id": 1, "method": "tools/call", "params": params });
            let mut out = Vec::new();
            server
                .serve_calls(line.to_string().as_bytes(), &mut out, |_, _, call| {
                    Ok(call.unwrap_or("nobody").to_owned())
                })
                .unwrap();
            let answer: Value = serde_json::from_slice(&out).unwrap();
            answer["result"]["content"][0]["text"].clone()
        };
        assert_eq!(said(json!({ CALL: "toolu_1" })), "toolu_1");
        assert_eq!(said(json!({ "progressToken": 2 })), "nobody");
    }
}
