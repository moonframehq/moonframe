//! Messages of an ntfy topic as they are, from whatever writes there: Uptime
//! Kuma, a backup script, `curl`.

use {
    crate::{
        event::{Event, State},
        source::{short, text},
    },
    serde_json::Value,
};

const BAD: &[&str] = &[
    "fire",
    "no_entry",
    "red_circle",
    "rotating_light",
    "skull",
    "warning",
    "x",
];
const GOOD: &[&str] = &[
    "green_circle",
    "heavy_check_mark",
    "tada",
    "white_check_mark",
];

pub fn event(message: &Value) -> Event {
    let at = message["time"].as_u64().unwrap_or(0);
    let tags = message["tags"].as_array().into_iter().flatten();
    let tags: Vec<&str> = tags.filter_map(Value::as_str).collect();
    // ntfy has no word for how things stand: its tags are what people use.
    let state = if tags.iter().any(|tag| GOOD.contains(tag)) {
        State::Ok
    } else if tags.iter().any(|tag| BAD.contains(tag)) {
        State::Fire
    } else {
        State::Info
    };
    let title = match text(message, "title") {
        "" => text(message, "topic"),
        title => title,
    };
    let mut event = Event::new(
        format!("n:{}", text(message, "id")),
        at,
        state,
        short(title, 80),
    );
    event.text = short(text(message, "message"), 300);
    event.url = Some(text(message, "click").to_owned()).filter(|url| !url.is_empty());
    event
}
