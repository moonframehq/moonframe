//! Any service that can send JSON to an address: the words that look like a
//! title, a text and a state are taken from where most put them.

use {
    crate::{
        event::{Event, State},
        source::{short, text},
    },
    serde_json::Value,
};

fn first<'a>(body: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .map(|key| text(body, key))
        .find(|found| !found.trim().is_empty())
}

/// What a service's word for how something is going means.
pub fn state(word: &str) -> State {
    match word.to_lowercase().as_str() {
        "alert" | "alerting" | "critical" | "down" | "error" | "failed" | "failure" | "fire"
        | "firing" | "offline" | "open" | "triggered" | "unhealthy" => State::Fire,
        "closed" | "healthy" | "ok" | "online" | "passed" | "recovered" | "resolved"
        | "success" | "up" => State::Ok,
        _ => State::Info,
    }
}

pub fn event(body: &Value, at: u64) -> Event {
    let title = first(body, &[
        "title", "name", "subject", "alert", "event", "type",
    ])
    .unwrap_or("Webhook");
    let said = first(body, &[
        "text",
        "message",
        "description",
        "body",
        "content",
        "summary",
    ])
    .unwrap_or("");
    let state = first(body, &["state", "status", "severity"]).map_or(State::Info, state);
    let thing = short(
        first(body, &["key", "id", "title", "name"]).unwrap_or(title),
        120,
    );
    let id = first(body, &["event_id", "delivery_id"]).map_or_else(
        || format!("w:{at}:{}", crate::keys::digest(&body.to_string())),
        |id| format!("w:{}", short(id, 120)),
    );
    let mut event = Event::new(id, at, state, thing);
    event.title = short(title, 80);
    event.text = short(said, 300);
    event.url = first(body, &["url", "link", "html_url"]).map(str::to_owned);
    event
}

pub fn plain(said: &str, at: u64) -> Event {
    let id = format!("w:{at}:{}", crate::keys::digest(said));
    let mut event = Event::new(id, at, State::Info, "Webhook");
    event.text = short(said, 300);
    event
}
