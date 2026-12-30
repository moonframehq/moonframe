//! Claude Code: `projects/<folder>/<session>.jsonl`, and for the agents a
//! session starts `<folder>/<session>/subagents/agent-<id>.jsonl`.

use {
    super::{Events, Reply, has, time},
    moonframe_past::{content, typed},
    moonkit_tokens::{Speed, Tokens},
    serde::{Deserialize, de::IgnoredAny},
    serde_json::Value,
    std::borrow::Cow,
};

/// Only what is needed: what was said makes up most of a log, and is passed
/// over.
#[derive(Deserialize)]
struct Line<'a> {
    #[serde(borrow)]
    timestamp: Cow<'a, str>,
    #[serde(borrow)]
    message: Message<'a>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    model: Cow<'a, str>,
    #[serde(borrow, default)]
    stop_reason: Option<Cow<'a, str>>,
    #[serde(default)]
    usage: Usage,
    #[serde(default)]
    #[allow(dead_code, reason = "named so that it is skipped, not kept")]
    content: IgnoredAny,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    input_tokens: i64,
    output_tokens: i64,
    cache_creation_input_tokens: i64,
    cache_read_input_tokens: i64,
    cache_creation: Option<Written>,
    output_tokens_details: Option<Details>,
    speed: Option<String>,
}

/// What was put in the cache, by how long it stays.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Written {
    ephemeral_5m_input_tokens: i64,
    ephemeral_1h_input_tokens: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Details {
    thinking_tokens: i64,
}

pub(super) fn line(bytes: &[u8], events: &mut Events) {
    if has(bytes, r#""type":"assistant""#) && has(bytes, r#""usage":{"#) {
        assistant(bytes, events);
    } else if has(bytes, r#""type":"user""#) && !has(bytes, r#""type":"tool_result""#) {
        user(bytes, events);
    }
}

fn assistant(bytes: &[u8], events: &mut Events) {
    let Ok(Line { timestamp, message }) = serde_json::from_slice(bytes) else {
        return;
    };
    let Some(at) = time(&timestamp) else {
        return;
    };
    let usage = message.usage;
    // Older versions say only how much was written: to the short cache.
    let written = usage.cache_creation.unwrap_or(Written {
        ephemeral_5m_input_tokens: usage.cache_creation_input_tokens,
        ephemeral_1h_input_tokens: 0,
    });
    // What Claude Code says in its own name, such as an error, is no reply.
    if message.model != "<synthetic>" {
        events.reply(Reply {
            at,
            id: message.id.as_deref().map(Into::into),
            model: message.model.into(),
            speed: usage.speed.as_deref().map(Speed::from).unwrap_or_default(),
            tokens: Tokens {
                input: usage.input_tokens,
                cache_write_5m: written.ephemeral_5m_input_tokens,
                cache_write_1h: written.ephemeral_1h_input_tokens,
                cache_read: usage.cache_read_input_tokens,
                output: usage.output_tokens,
                reasoning: usage
                    .output_tokens_details
                    .unwrap_or_default()
                    .thinking_tokens,
            }
            .clamped(),
        });
    }
    // `tool_use` and `pause_turn` go on.
    if let Some("end_turn" | "stop_sequence" | "max_tokens" | "refusal") =
        message.stop_reason.as_deref()
    {
        events.end(at, message.id.as_deref());
    }
}

/// Only what the user typed begins a turn: not what a tool answered, nor what
/// Claude Code adds for itself.
fn user(bytes: &[u8], events: &mut Events) {
    let line: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let set = |key: &str| line[key].as_bool().unwrap_or_default();
    if line["type"] != "user" || set("isMeta") || set("isSidechain") || set("isCompactSummary") {
        return;
    }
    let said = content(&line["message"]["content"]);
    if said.starts_with("[Request interrupted by user") {
        return events.stop();
    }
    let at = line["timestamp"].as_str().and_then(time);
    // A picture alone says nothing in words.
    let pictured = has(bytes, r#""type":"image""#);
    if let Some(at) = at.filter(|_| pictured || typed(&said).is_some()) {
        events.begin(at);
    }
}
