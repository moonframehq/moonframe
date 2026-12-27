//! A tool as the launcher shows it, and what was typed as its arguments.

use serde_json::{Map, Value, json};

/// Descriptions are the server's words, and some run to pages.
const DETAIL: usize = 300;

/// What the views show of the tools a server listed.
pub(super) fn shown(tools: &[Value]) -> Vec<Value> {
    tools.iter().filter_map(tool).collect()
}

fn tool(tool: &Value) -> Option<Value> {
    let name = tool["name"].as_str()?;
    // The gateway names each `server__tool`.
    let (server, own) = name.split_once("__").unwrap_or(("", name));
    let title = tool["title"]
        .as_str()
        .map_or_else(|| spaced(own), str::to_owned);
    let detail = tool["description"].as_str().unwrap_or_default();
    // It also starts each description with the server's name.
    let detail = detail
        .strip_prefix(&format!("[{server}] "))
        .unwrap_or(detail);
    Some(json!({
        "name": name,
        "server": server,
        "title": title,
        "detail": cut(detail),
        "fields": fields(&tool["inputSchema"]),
    }))
}

/// The arguments to ask for: those it must have, or, when it must have none,
/// the first it may.
fn fields(schema: &Value) -> Vec<Value> {
    let Some(all) = schema["properties"].as_object() else {
        return Vec::new();
    };
    let field = |name: &str, needed: bool| {
        let about = &all.get(name).unwrap_or(&Value::Null);
        json!({
            "name": name,
            "title": spaced(name),
            "detail": cut(about["description"].as_str().unwrap_or_default()),
            "needed": needed,
            "choices": about["enum"],
        })
    };
    let needed: Vec<Value> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| Some(field(name.as_str()?, true)))
        .collect();
    if !needed.is_empty() {
        return needed;
    }
    all.keys().take(1).map(|name| field(name, false)).collect()
}

/// `typed`, by field, as the types `tool` takes.
pub(super) fn arguments(tool: &Value, typed: &Map<String, Value>) -> Result<Value, String> {
    let mut arguments = Map::new();
    for (name, value) in typed {
        let Some(text) = value.as_str().filter(|text| !text.is_empty()) else {
            continue;
        };
        let about = &tool["inputSchema"]["properties"][name.as_str()];
        let value = value_of(about, text)
            .ok_or_else(|| format!("{} is not {}", spaced(name), wanted(about)))?;
        arguments.insert(name.clone(), value);
    }
    Ok(Value::Object(arguments))
}

fn value_of(about: &Value, text: &str) -> Option<Value> {
    if about["type"].as_str().is_none_or(|kind| kind == "string") {
        return Some(json!(text));
    }
    let value: Option<Value> = serde_json::from_str(text.trim()).ok();
    match about["type"].as_str()? {
        "integer" => value.filter(|value| value.is_i64() || value.is_u64()),
        "number" => value.filter(Value::is_number),
        "boolean" => match text.trim().to_lowercase().as_str() {
            "true" | "yes" => Some(json!(true)),
            "false" | "no" => Some(json!(false)),
            _ => None,
        },
        // "a, b" is a list of words; anything else is JSON.
        "array" => Some(
            value
                .filter(Value::is_array)
                .unwrap_or_else(|| text.split(',').map(|word| json!(word.trim())).collect()),
        ),
        "object" => value.filter(Value::is_object),
        _ => value,
    }
}

fn wanted(about: &Value) -> &'static str {
    match about["type"].as_str() {
        Some("integer") => "a whole number",
        Some("number") => "a number",
        Some("boolean") => "yes or no",
        _ => "JSON of the kind the tool takes",
    }
}

/// `create_issue` and `createIssue` as "Create issue".
fn spaced(name: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for c in name.chars() {
        if matches!(c, '_' | '-' | '.') {
            out.push(' ');
        } else if c.is_uppercase() && before.is_lowercase() {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else if out.is_empty() {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        before = c;
    }
    out
}

fn cut(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default();
    line.chars().take(DETAIL).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_asks_for_what_it_needs() {
        let listed = json!({ "name": "linear__create_issue", "inputSchema": {
            "properties": { "title": { "type": "string" }, "notes": { "type": "string" } },
            "required": ["title"],
        }});
        let shown = &shown(&[listed])[0];
        assert_eq!(shown["server"], "linear");
        assert_eq!(shown["title"], "Create issue");
        let names: Vec<_> = shown["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| &f["name"])
            .collect();
        assert_eq!(names, ["title"]);
    }

    #[test]
    fn typed_words_become_the_types_a_tool_takes() {
        let tool = json!({ "inputSchema": { "properties": {
            "n": { "type": "integer" }, "on": { "type": "boolean" },
            "tags": { "type": "array" }, "text": { "type": "string" },
        }}});
        let typed = |value: Value| arguments(&tool, value.as_object().unwrap_or(&Map::new()));
        assert_eq!(
            typed(json!({ "n": "3", "on": "yes", "tags": "a, b", "text": "7" })),
            Ok(json!({ "n": 3, "on": true, "tags": ["a", "b"], "text": "7" }))
        );
        assert_eq!(typed(json!({ "text": "" })), Ok(json!({})));
        assert!(typed(json!({ "n": "three" })).is_err());
    }
}
