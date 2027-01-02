//! The agent may write a draft. It never opens, sends or copies anything:
//! the user finds the draft under `/report` and reviews it there.
use {
    super::{Draft, Kind, LONGEST, clean},
    serde_json::{Value, json},
};

pub const TOOL: &str = "draft_report";

pub fn schema() -> Value {
    json!({"type":"function","function":{
        "name": TOOL,
        "description": "Draft a public GitHub issue about Lumen, the terminal app this chat runs in. Use it only when the user asks to report a problem with Lumen or suggest an idea for it, never for their own project. The user reviews the draft and submits it. Leave out secrets, names, paths, code and anything else private from the chat.",
        "parameters": {"type":"object","properties":{
            "kind": {"type":"string","enum":["bug","idea"]},
            "text": {"type":"string","description":"Plain text under 1500 characters. For a bug: what happened, what was expected and the steps. For an idea: what would help and why."}
        },"required":["kind","text"],"additionalProperties":false}
    }})
}

/// The error text goes back to the model so it can correct the call.
pub fn parse(args: &Value) -> Result<Draft, &'static str> {
    let kind = match args["kind"].as_str() {
        Some("bug") => Kind::Bug,
        Some("idea") => Kind::Idea,
        _ => return Err("kind must be bug or idea"),
    };
    let text = clean(args["text"].as_str().unwrap_or_default());
    let text = text.trim();
    if text.is_empty() {
        return Err("text is empty");
    }
    if text.len() > LONGEST {
        return Err("text is too long");
    }
    Ok(Draft {
        kind,
        text: text.to_owned(),
        by_agent: true,
    })
}

/// Sent as an ordinary, visible message when the user asks for a draft.
pub fn prompt(words: &str) -> String {
    let mut prompt =
        "Draft a report about Lumen itself from this chat, using the draft_report tool.".to_owned();
    let words = words.trim();
    if !words.is_empty() {
        prompt.push_str(" What I noticed: ");
        prompt.push_str(words);
    }
    prompt
}
