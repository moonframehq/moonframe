//! Opt-in stdio shim. The gateway's Tool projection has no _meta. Keep the
//! resource URI from this exact child and embed its UI on successful calls.
//! The only request we originate is resources/read, never a second tool call.

use {
    super::resource,
    herdr_mcp::MAX_GATEWAY_MESSAGE,
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        io::{self, BufRead, BufReader, Read as _, Write},
        process::{Command, Stdio},
        sync::mpsc::{self, Receiver},
        thread,
        time::{Duration, Instant},
    },
};

/// The program and arguments are the command the user added, passed as
/// separate words under the gateway's existing cleared environment.
pub fn stdio(words: &[String]) -> io::Result<()> {
    bridge(words, io::stdin().lock(), io::stdout().lock())
}

pub(super) fn bridge(
    words: &[String],
    requests: impl BufRead,
    client: impl Write,
) -> io::Result<()> {
    let Some((program, args)) = words.split_first() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| {
        let input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let (send, replies) = mpsc::sync_channel(4);
        thread::Builder::new()
            .name("mcp-app-read".into())
            .spawn(move || {
                let mut reader = BufReader::new(output);
                while let Ok(Some(message)) = read(&mut reader) {
                    if send.send(message).is_err() {
                        break;
                    }
                }
            })?;
        proxy(requests, client, input, replies)
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn read(reader: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_GATEWAY_MESSAGE as u64 + 2)
        .read_until(b'\n', &mut bytes)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.len() > MAX_GATEWAY_MESSAGE + 1 || bytes.last() != Some(&b'\n') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

fn write(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    writeln!(writer, "{message}")?;
    writer.flush()
}

fn answer(
    replies: &Receiver<Value>,
    client: &mut impl Write,
    id: &Value,
    timeout: Duration,
) -> io::Result<Value> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .ok_or(io::ErrorKind::TimedOut)?;
        let msg = replies
            .recv_timeout(left)
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        if msg["jsonrpc"] != "2.0" {
            continue;
        }
        if msg.get("method").is_some() {
            if msg.get("id").is_none() {
                write(client, &msg)?;
            }
            continue;
        }
        if msg.get("id") == Some(id) {
            return Ok(msg);
        }
    }
}

// Opting into the UI extension may add tools meant only for app code.
// Keep those out of both the projected list and the callable inventory.
fn model_visible(tool: &Value) -> bool {
    tool["_meta"]["ui"]
        .get("visibility")
        .is_none_or(|visibility| {
            visibility
                .as_array()
                .is_some_and(|list| list.iter().any(|v| v == "model"))
        })
}

/// Gateway requests are serialized and use numeric IDs. Private reads have
/// fresh string IDs so a late reply cannot be mistaken for the next call.
fn proxy(
    mut requests: impl BufRead,
    mut client: impl Write,
    mut child: impl Write,
    replies: Receiver<Value>,
) -> io::Result<()> {
    let mut resources = BTreeMap::new();
    while let Some(mut request) = read(&mut requests)? {
        if request["method"] == "initialize" {
            request["params"]["capabilities"]["extensions"]["io.modelcontextprotocol/ui"] =
                json!({"mimeTypes":[resource::MIME]});
        }
        if request["method"] == "tools/call"
            && !request["params"]["name"]
                .as_str()
                .is_some_and(|name| resources.contains_key(name))
        {
            write(
                &mut client,
                &json!({"jsonrpc":"2.0","id":request["id"],
                "error":{"code":-32601,"message":"Unavailable tool"}}),
            )?;
            continue;
        }
        write(&mut child, &request)?;
        let Some(id) = request.get("id") else {
            continue;
        };
        let mut response = answer(&replies, &mut client, id, Duration::from_secs(300))?;
        match request["method"].as_str() {
            Some("tools/list") => {
                if request["params"].get("cursor").is_none() {
                    resources.clear();
                }
                if let Some(tools) = response
                    .pointer_mut("/result/tools")
                    .and_then(Value::as_array_mut)
                {
                    tools.retain(|tool| {
                        let Some(name) = tool["name"]
                            .as_str()
                            .filter(|s| crate::approval::valid_tool(s))
                        else {
                            return false;
                        };
                        if !model_visible(tool) || resources.len() >= 256 {
                            return false;
                        }
                        resources.insert(
                            name.to_owned(),
                            resource::advertised(tool).map(str::to_owned),
                        );
                        true
                    });
                }
            },
            Some("tools/call") if response.get("error").is_none() => {
                let result = &response["result"];
                let uri = request["params"]["name"]
                    .as_str()
                    .and_then(|name| resources.get(name))
                    .and_then(Option::as_deref);
                if let Some(uri) = uri
                    && result.get("isError").is_none_or(|error| error == false)
                    && let Some(content) = result["content"].as_array()
                    && !content.iter().any(|item| {
                        item["type"] == "resource" && resource::profile(&item["resource"])
                    })
                    && let Some(resource) = fetch(&mut child, &replies, &mut client, uri)
                    && let Some(content) = response["result"]["content"].as_array_mut()
                {
                    content.push(json!({"type":"resource","resource":resource}));
                    if serde_json::to_vec(&response)?.len() > MAX_GATEWAY_MESSAGE
                        && let Some(content) = response["result"]["content"].as_array_mut()
                    {
                        content.pop();
                    }
                }
            },
            _ => {},
        }
        write(&mut client, &response)?;
    }
    Ok(())
}

fn fetch(
    child: &mut impl Write,
    replies: &Receiver<Value>,
    client: &mut impl Write,
    uri: &str,
) -> Option<Value> {
    let id = Value::String(uuid::Uuid::new_v4().to_string());
    write(
        child,
        &json!({"jsonrpc":"2.0","id":id,"method":"resources/read","params":{"uri":uri}}),
    )
    .ok()?;
    let response = answer(replies, client, &id, Duration::from_secs(4)).ok()?;
    if response.get("error").is_some() {
        return None;
    }
    let [resource] = response["result"]["contents"].as_array()?.as_slice() else {
        return None;
    };
    if resource["uri"] != uri {
        return None;
    }
    let html = resource::html(resource)?;
    Some(json!({"uri":uri,"mimeType":resource::MIME,"text":html}))
}
