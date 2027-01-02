//! What lasts: events and sources in `storage`, secrets in the keyring.

use {
    crate::{
        event::Event,
        log::Log,
        relay::Identity,
        source::{Private, Source},
    },
    moonframe_provider::host_call,
    serde::{Serialize, de::DeserializeOwned},
    serde_json::{Value, json},
    std::collections::BTreeMap,
};

const EVENT: &str = "event/";

fn get<T: DeserializeOwned>(key: &str) -> Result<Option<T>, String> {
    let kept: Value = host_call("storage", "get", &json!({ "key": key }))?;
    Ok(serde_json::from_value(kept["value"].clone()).ok())
}

pub fn set(key: &str, value: &impl Serialize) -> Result<(), String> {
    let kept: Result<Value, String> =
        host_call("storage", "set", &json!({ "key": key, "value": value }));
    kept.map(drop)
}

pub fn events() -> Result<Log, String> {
    let (mut all, mut after) = (Vec::new(), String::new());
    loop {
        let mut asked = json!({ "prefix": EVENT, "limit": 1000 });
        if !after.is_empty() {
            asked["after"] = json!(after);
        }
        let page: Value = host_call("storage", "keys", &asked)?;
        let keys: Vec<&str> = page["keys"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let Some(last) = keys.last() else {
            return Ok(Log::load(all));
        };
        after = (*last).to_owned();
        for key in keys {
            all.extend(get::<Event>(key)?);
        }
    }
}

pub fn keep(event: &Event) -> Result<(), String> {
    set(&format!("{EVENT}{}", event.id), event)
}

pub fn drop_event(id: &str) {
    let _: Result<Value, String> = host_call(
        "storage",
        "delete",
        &json!({ "key": format!("{EVENT}{id}") }),
    );
}

pub fn sources() -> Result<Vec<Source>, String> {
    Ok(get("sources")?.unwrap_or_default())
}

pub fn snoozed() -> Result<BTreeMap<String, u64>, String> {
    Ok(get("snoozed")?.unwrap_or_default())
}

fn secret<T: DeserializeOwned>(name: &str) -> Result<Option<T>, String> {
    let kept: Value = host_call("secrets", "get", &json!({ "name": name }))?;
    Ok(kept["value"]
        .as_str()
        .and_then(|text| serde_json::from_str(text).ok()))
}

fn keep_secret(name: &str, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string(value).map_err(|error| error.to_string())?;
    let kept: Result<Value, String> =
        host_call("secrets", "set", &json!({ "name": name, "value": text }));
    kept.map(drop)
}

pub fn private(source: &str) -> Result<Option<Private>, String> {
    secret(&format!("source-{source}"))
}

pub fn keep_private(source: &str, private: &Private) -> Result<(), String> {
    keep_secret(&format!("source-{source}"), private)
}

pub fn drop_private(source: &str) {
    let name = format!("source-{source}");
    let _: Result<Value, String> = host_call("secrets", "delete", &json!({ "name": name }));
}

pub fn identity() -> Result<Option<Identity>, String> {
    secret("relay")
}

pub fn keep_identity(identity: &Identity) -> Result<(), String> {
    keep_secret("relay", identity)
}
