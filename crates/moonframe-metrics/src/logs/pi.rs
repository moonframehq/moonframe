//! Pi: `sessions/<folder>/<time>_<id>.jsonl`.

use {
    super::{Events, Reply, count, has, time},
    moonkit_tokens::{Speed, Tokens},
    serde_json::Value,
};

pub(super) fn line(bytes: &[u8], events: &mut Events) {
    if !has(bytes, r#""role":"user""#) && !has(bytes, r#""role":"assistant""#) {
        return;
    }
    let line: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let message = &line["message"];
    let Some(at) = line["timestamp"].as_str().and_then(time) else {
        return;
    };
    match message["role"].as_str() {
        Some("user") => events.begin(at),
        Some("assistant") => {
            let usage = &message["usage"];
            events.reply(Reply {
                at,
                id: None,
                model: message["model"].as_str().unwrap_or_default().into(),
                speed: Speed::Standard,
                tokens: Tokens {
                    input: count(usage, "input"),
                    cache_write_5m: count(usage, "cacheWrite"),
                    cache_write_1h: 0,
                    cache_read: count(usage, "cacheRead"),
                    output: count(usage, "output"),
                    reasoning: 0,
                }
                .clamped(),
            });
            match message["stopReason"].as_str() {
                Some("toolUse") => {},
                Some("aborted") => events.stop(),
                _ => events.end(at, None),
            }
        },
        _ => {},
    }
}
