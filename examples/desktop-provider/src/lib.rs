//! Real Wasm/portable guest fixture exercising `desktop.objects` and
//! `desktop.actions` through `moonframe_provider::desktop` over unchanged WIT.
//!
//! Runs as a prebuilt `wasm32-wasip2` component on both GPUI and Rune, or
//! compiled natively via `moonframe_providers::Portable`.

use {
    moonframe_provider::{
        Provider,
        desktop::{self, Description, Offer, Snapshot, Watch},
        host_call,
    },
    serde_json::{Value, json},
};

pub struct DesktopFixture {
    object: Option<String>,
    auto: bool,
    ran_auto: bool,
    last: Value,
    events: Vec<Value>,
    ordinary: Vec<Value>,
}

impl DesktopFixture {
    fn snapshot_json(snap: &Snapshot) -> Value {
        json!({
            "op": snap.op,
            "seq": snap.seq.to_string(),
            "state": snap.state.as_str(),
            "code": snap.code,
            "progress": snap.progress,
        })
    }

    fn description_json(desc: &Description) -> Value {
        json!({
            "kind": desc.kind,
            "label": desc.label,
            "representations": desc.representations,
        })
    }

    fn offers_json(offers: &[Offer]) -> Value {
        Value::Array(
            offers
                .iter()
                .map(|offer| {
                    json!({
                        "offer": offer.offer,
                        "title_key": offer.title_key,
                        "availability": offer.availability.as_str(),
                        "representation": offer.representation,
                    })
                })
                .collect(),
        )
    }

    fn watch_json(watch: &Watch) -> Value {
        json!({
            "subscription": watch.subscription,
            "snapshot": Self::snapshot_json(&watch.snapshot),
        })
    }

    fn outcome<T>(
        op: &str,
        result: Result<T, desktop::Error>,
        encode: impl FnOnce(T) -> Value,
    ) -> Value {
        match result {
            Ok(value) => json!({ "op": op, "ok": true, "value": encode(value) }),
            Err(desktop::Error::Code(code)) => json!({ "op": op, "ok": false, "code": code }),
            Err(desktop::Error::Host(error)) => {
                json!({ "op": op, "ok": false, "host_error": error })
            },
        }
    }

    fn published(&self) -> Value {
        json!({
            "last": self.last,
            "events": self.events,
            "ordinary": self.ordinary,
        })
    }
}

impl Provider for DesktopFixture {
    fn start(settings: Value) -> Result<Self, String> {
        let object = settings
            .get("object")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let auto = settings
            .get("auto")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Self {
            object,
            auto,
            ran_auto: false,
            last: Value::Null,
            events: Vec::new(),
            ordinary: Vec::new(),
        })
    }

    fn tick(&mut self) -> Option<Value> {
        if !self.auto || self.ran_auto {
            return None;
        }
        self.ran_auto = true;
        let object = self.object.as_deref().unwrap_or("obj-fixture");
        let described = Self::outcome("describe", desktop::describe(object), |d| {
            Self::description_json(&d)
        });
        let discovered = Self::outcome("discover", desktop::discover(object), |offers| {
            Self::offers_json(&offers)
        });
        self.last = json!({
            "op": "auto",
            "describe": described,
            "discover": discovered,
        });
        Some(self.published())
    }

    fn receive(&mut self, message: Value) -> Option<Value> {
        match desktop::parse_event(&message) {
            Ok(Some(event)) => {
                // Treat notifications as hints: query `status` for authoritative state.
                let authoritative = Self::outcome("status", desktop::status(&event.op), |s| {
                    Self::snapshot_json(&s)
                });
                self.events.push(json!({
                    "subscription": event.subscription,
                    "op": event.op,
                    "seq": event.seq.to_string(),
                    "state": event.state.as_str(),
                    "code": event.code,
                    "progress": event.progress,
                    "authoritative": authoritative,
                }));
                return Some(self.published());
            },
            Ok(None) => {},
            Err(problem) => {
                self.events
                    .push(json!({ "invalid_event": problem.to_string() }));
                return Some(self.published());
            },
        }
        let Some(cmd) = message.get("cmd").and_then(Value::as_str) else {
            self.ordinary.push(message);
            return Some(self.published());
        };
        let target_object = message
            .get("object")
            .and_then(Value::as_str)
            .or(self.object.as_deref())
            .unwrap_or("");
        self.last = match cmd {
            "describe" => Self::outcome("describe", desktop::describe(target_object), |d| {
                Self::description_json(&d)
            }),
            "discover" => Self::outcome("discover", desktop::discover(target_object), |offers| {
                Self::offers_json(&offers)
            }),
            "invoke" => {
                let request = message.get("request").and_then(Value::as_str).unwrap_or("");
                let offer = message.get("offer").and_then(Value::as_str).unwrap_or("");
                Self::outcome(
                    "invoke",
                    desktop::invoke(request, offer, target_object),
                    |snap| Self::snapshot_json(&snap),
                )
            },
            "status" => {
                let op = message.get("op").and_then(Value::as_str).unwrap_or("");
                Self::outcome("status", desktop::status(op), |snap| {
                    Self::snapshot_json(&snap)
                })
            },
            "cancel" => {
                let op = message.get("op").and_then(Value::as_str).unwrap_or("");
                Self::outcome("cancel", desktop::cancel(op), |snap| {
                    Self::snapshot_json(&snap)
                })
            },
            "watch" => {
                let op = message.get("op").and_then(Value::as_str).unwrap_or("");
                let after = message
                    .get("after")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| message.get("after").and_then(Value::as_u64))
                    .unwrap_or(0);
                Self::outcome("watch", desktop::watch(op, after), |watch| {
                    Self::watch_json(&watch)
                })
            },
            "unwatch" => {
                let sub = message
                    .get("subscription")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                Self::outcome(
                    "unwatch",
                    desktop::unwatch(sub),
                    |closed| json!({ "closed": closed }),
                )
            },
            "raw" => {
                let capability = message
                    .get("capability")
                    .and_then(Value::as_str)
                    .unwrap_or(desktop::ACTIONS_CAPABILITY);
                let method = message.get("method").and_then(Value::as_str).unwrap_or("");
                let args = message.get("args").cloned().unwrap_or(Value::Null);
                match host_call::<Value, Value>(capability, method, &args) {
                    Ok(value) => json!({ "op": "raw", "ok": true, "value": value }),
                    Err(error) => json!({ "op": "raw", "ok": false, "host_error": error }),
                }
            },
            other => json!({ "op": "unknown_cmd", "cmd": other }),
        };
        Some(self.published())
    }
}

moonframe_provider::export!(DesktopFixture);
