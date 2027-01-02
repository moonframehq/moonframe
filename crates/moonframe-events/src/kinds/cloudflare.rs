//! Cloudflare's notifications: its generic webhook, and the history it keeps
//! of them for 30 days.

use {
    crate::{
        event::{Event, Heard, State},
        source::{Ask, Pulled, Since, short, text},
        time,
    },
    serde_json::{Value, json},
};

/// ntfy fills this in from the webhook's JSON; [`unpack`] reads it.
pub const TEMPLATE: &str = "c1\t{{.name}}\t{{.alert_type}}\t{{.alert_event}}\t{{.alert_correlation_id}}\t{{.ts}}\n{{.text}}";
const PAGE: usize = 100;

pub fn unpack(said: &str) -> Value {
    let (head, text) = said.split_once('\n').unwrap_or((said, ""));
    let parts: Vec<&str> = head
        .split('\t')
        .map(|part| {
            if part == "<no value>" {
                ""
            } else {
                part
            }
        })
        .collect();
    let part = |at: usize| parts.get(at).copied().unwrap_or("");
    json!({
        "name": part(1), "alert_type": part(2), "alert_event": part(3),
        "alert_correlation_id": part(4), "ts": part(5).parse::<f64>().ok(), "text": text,
    })
}

fn state(body: &Value) -> State {
    match text(body, "alert_event") {
        "ALERT_STATE_EVENT_START" => State::Fire,
        "ALERT_STATE_EVENT_END" => State::Ok,
        _ => State::Info,
    }
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn events(body: &Value, at: u64) -> Vec<Event> {
    let at = body["ts"]
        .as_f64()
        .filter(|ts| *ts > 0.0)
        .map_or(at, |ts| ts as u64);
    let name = [
        text(body, "name"),
        text(body, "policy_name"),
        text(body, "alert_type"),
        "Cloudflare",
    ]
    .into_iter()
    .find(|name| !name.is_empty())
    .unwrap_or_default();
    let (state, one) = (state(body), text(body, "alert_correlation_id"));
    let id = format!(
        "cf:{}:{}:{at}",
        short(one, 80),
        crate::keys::digest(&format!("{name}{}", text(body, "text")))
    );
    // Each alert that starts has an end of its own.
    let thing = if one.is_empty() || state == State::Info {
        name.to_owned()
    } else {
        format!("{name}/{one}")
    };
    let mut event = Event::new(id, at, state, short(&thing, 160));
    event.title = short(name, 80);
    event.text = short(text(body, "text"), 300);
    event.url = Some("https://dash.cloudflare.com/?to=/:account/notifications".to_owned());
    vec![event]
}

pub fn ask(since: &Since<'_>) -> Option<Ask> {
    page(since, 1)
}

fn page(since: &Since<'_>, page: usize) -> Option<Ask> {
    let account = since.source.account.as_ref()?;
    Some(Ask {
        step: page.to_string(),
        url: format!(
            "https://api.cloudflare.com/client/v4/accounts/{account}/alerting/v3/history?per_page={PAGE}&page={page}&since={}",
            time::text(since.from)
        ),
        signed: true,
    })
}

pub fn pulled(since: &Since<'_>, step: &str, body: &Value) -> Result<Pulled, String> {
    let all = body["result"]
        .as_array()
        .ok_or("Cloudflare's history could not be read.")?;
    let events = all.iter().filter_map(|one| {
        let at = time::parse(text(one, "sent"))?;
        // What was sent is there as JSON, or as the text of it.
        let sent = match &one["alert_body"] {
            Value::String(text) => {
                serde_json::from_str(text).unwrap_or_else(|_| json!({ "text": text }))
            },
            other => other.clone(),
        };
        let mut body = if sent.is_object() {
            sent
        } else {
            json!({})
        };
        body["ts"] = json!(at);
        for (key, from) in [
            ("name", "name"),
            ("alert_type", "alert_type"),
            ("text", "description"),
        ] {
            if text(&body, key).is_empty() {
                body[key] = one[from].clone();
            }
        }
        let mut event = events(&body, at).pop()?;
        // One is listed for each way it was sent.
        event.id = format!(
            "ch:{at}:{}:{:?}",
            crate::keys::digest(&event.thing),
            event.state
        );
        event.heard = Heard::Pull;
        Some(event)
    });
    let number: usize = step.parse().unwrap_or(1);
    let more = all.len() == PAGE;
    Ok(Pulled {
        events: events.collect(),
        next: if more && number < 20 {
            page(since, number + 1)
        } else {
            None
        },
        cut: more && number >= 20,
        ..Pulled::default()
    })
}
