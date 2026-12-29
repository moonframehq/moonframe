//! Codex: `sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl`. Its lines
//! begin with their time and kind, and it says all it used so far.

use {
    super::{Events, Reply, count, has, time},
    moonkit_tokens::{Speed, Tokens},
    serde_json::Value,
};

/// How far into a line its time and kinds are.
const HEAD: usize = 240;

const KINDS: [&str; 5] = [
    r#""task_complete""#,
    r#""task_started""#,
    r#""token_count""#,
    r#""turn_aborted""#,
    r#""turn_context""#,
];

pub(super) fn line(bytes: &[u8], events: &mut Events) {
    let head = &bytes[..bytes.len().min(HEAD)];
    if !KINDS.iter().any(|kind| has(head, kind)) {
        return;
    }
    let line: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let payload = &line["payload"];
    if line["type"] == "turn_context" {
        if let Some(model) = payload["model"].as_str() {
            events.model = model.into();
        }
        return;
    }
    let Some(at) = line["timestamp"].as_str().and_then(time) else {
        return;
    };
    if line["type"] != "event_msg" {
        return;
    }
    match payload["type"].as_str() {
        Some("task_started") => events.begin(at),
        Some("task_complete") => events.end(at, None),
        Some("turn_aborted") => events.stop(),
        Some("token_count") => used(&payload["info"]["total_token_usage"], at, events),
        _ => {},
    }
}

/// Keeps what was used since the last time it said. Its input has what came
/// out of the cache in it.
fn used(total: &Value, at: i64, events: &mut Events) {
    if !total.is_object() {
        return;
    }
    let cached = count(total, "cached_input_tokens");
    let written = count(total, "cache_write_input_tokens");
    let now = Tokens {
        input: count(total, "input_tokens")
            .saturating_sub(cached)
            .saturating_sub(written),
        cache_write_5m: written,
        cache_write_1h: 0,
        cache_read: cached,
        output: count(total, "output_tokens"),
        reasoning: count(total, "reasoning_output_tokens"),
    }
    .clamped();
    let before = events.total.replace(now).unwrap_or_default();
    // A total that went down began again.
    let more = |of: fn(&Tokens) -> i64| {
        let (now, before) = (of(&now), of(&before));
        if now >= before {
            now - before
        } else {
            now
        }
    };
    let reply = Reply {
        at,
        id: None,
        model: events.model.clone(),
        speed: Speed::Standard,
        tokens: Tokens {
            input: more(|tokens| tokens.input),
            cache_write_5m: more(|tokens| tokens.cache_write_5m),
            cache_write_1h: 0,
            cache_read: more(|tokens| tokens.cache_read),
            output: more(|tokens| tokens.output),
            reasoning: more(|tokens| tokens.reasoning),
        },
    };
    events.reply(reply);
}
