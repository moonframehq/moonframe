//! Only the MCP Apps profile, never generic HTML, links, or model text.
use {
    base64::{Engine as _, engine::general_purpose::STANDARD},
    serde_json::{Value, json},
};

pub(super) const MIME: &str = "text/html;profile=mcp-app";
const MAX_HTML: usize = 512 * 1024;
const HOST: &str = include_str!("host.html");

fn uri(value: &Value) -> Option<&str> {
    let uri = value.as_str()?;
    if uri.len() > 2048
        || !uri.starts_with("ui://")
        || uri.contains(['\\', '#', '@'])
        || uri.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let parsed = url::Url::parse(uri).ok()?;
    parsed.host_str()?;
    Some(uri)
}

pub(super) fn advertised(tool: &Value) -> Option<&str> {
    let meta = tool.get("_meta")?;
    uri(meta["ui"]
        .get("resourceUri")
        .or_else(|| meta.get("ui/resourceUri"))?)
}

pub(super) fn profile(resource: &Value) -> bool {
    resource["mimeType"].as_str().is_some_and(|mime| {
        let Some((kind, profile)) = mime.split_once(';') else {
            return false;
        };
        kind.trim().eq_ignore_ascii_case("text/html") && profile.trim() == "profile=mcp-app"
    })
}

pub(super) fn html(resource: &Value) -> Option<String> {
    uri(&resource["uri"])?;
    if !profile(resource) {
        return None;
    }
    let html = match (resource.get("text"), resource.get("blob")) {
        (Some(Value::String(text)), None) if text.len() <= MAX_HTML => text.clone(),
        (None, Some(Value::String(blob))) if blob.len() <= MAX_HTML * 2 => {
            String::from_utf8(STANDARD.decode(blob).ok()?).ok()?
        },
        _ => return None,
    };
    (html.len() <= MAX_HTML && !html.trim().is_empty()).then_some(html)
}

/// One self-contained document, never written to a file. The packet cannot
/// end the script element, even if the tool supplied literal closing tags.
pub(super) fn document(packet: &Value) -> Option<String> {
    if !packet["input"].is_object() || !packet["result"]["content"].is_array() {
        return None;
    }
    let html = html(&packet["resource"])?;
    let data = json!({"html":html, "input":packet["input"], "result":packet["result"]});
    let encoded = serde_json::to_string(&data).ok()?.replace('<', "\\u003c");
    (encoded.len() <= 1024 * 1024).then(|| HOST.replacen("__MCP_PACKET__", &encoded, 1))
}
