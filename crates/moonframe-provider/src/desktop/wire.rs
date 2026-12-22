//! Strict, bounded JSON v1 encoding and decoding for the guest desktop SDK.
//! Rejects duplicate keys at any depth, unknown fields, unsupported versions,
//! non-canonical counters and control payloads larger than 64 KiB.

use {
    super::{
        Availability, CONTROL_LIMIT, Description, DesktopEvent, Error, Offer, OperationState,
        Snapshot, VERSION, Watch,
    },
    serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor},
    serde_json::{Map, Value},
    std::fmt,
};

const MAX_DEPTH: usize = 16;
const MAX_NODES: usize = 8192;

pub(super) fn valid_id(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

pub(super) fn encode_request(fields: &[(&str, Value)]) -> Result<String, Error> {
    let mut map = Map::with_capacity(fields.len() + 1);
    map.insert("v".to_owned(), Value::from(VERSION));
    for (key, value) in fields {
        map.insert((*key).to_owned(), value.clone());
    }
    let text = serde_json::to_string(&Value::Object(map))
        .map_err(|e| Error::Host(format!("cannot encode desktop request: {e}")))?;
    if text.len() > CONTROL_LIMIT {
        return Err(Error::Host(format!(
            "desktop request exceeds {CONTROL_LIMIT} bytes"
        )));
    }
    Ok(text)
}

pub(super) fn decode_envelope(text: &str) -> Result<Value, Error> {
    if text.len() > CONTROL_LIMIT {
        return Err(Error::Host(format!(
            "desktop response exceeds {CONTROL_LIMIT} bytes"
        )));
    }
    let value = parse_strict_json(text)?;
    let Value::Object(mut map) = value else {
        return Err(Error::Host("desktop response must be a JSON object".into()));
    };
    let version = map
        .remove("v")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| Error::Host("desktop response missing integer version `v`".into()))?;
    if version != VERSION {
        return Err(Error::Host(format!(
            "unsupported desktop response version `{version}`"
        )));
    }
    let ok = map
        .remove("ok")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| Error::Host("desktop response missing boolean `ok`".into()))?;
    if ok {
        let value = map
            .remove("value")
            .ok_or_else(|| Error::Host("desktop response missing `value`".into()))?;
        if !map.is_empty() {
            return Err(Error::Host("desktop response has unknown fields".into()));
        }
        Ok(value)
    } else {
        let code = map
            .remove("code")
            .and_then(|v| match v {
                Value::String(s) => Some(s),
                _ => None,
            })
            .ok_or_else(|| Error::Host("desktop error response missing `code`".into()))?;
        if !map.is_empty() {
            return Err(Error::Host(
                "desktop error response has unknown fields".into(),
            ));
        }
        if !valid_id(&code) {
            return Err(Error::Host("desktop error code is invalid".into()));
        }
        Err(Error::Code(code))
    }
}

pub(super) fn decode_description(value: Value) -> Result<Description, Error> {
    let mut map = expect_object(value, "description")?;
    let kind = take_string(&mut map, "kind")?;
    let label = take_string(&mut map, "label")?;
    let reps_value = map
        .remove("representations")
        .ok_or_else(|| Error::Host("description missing `representations`".into()))?;
    reject_extra(&map, "description")?;
    let Value::Array(items) = reps_value else {
        return Err(Error::Host(
            "description `representations` must be an array".into(),
        ));
    };
    let mut representations = Vec::with_capacity(items.len());
    for item in items {
        let Value::String(rep) = item else {
            return Err(Error::Host(
                "description representation must be a string".into(),
            ));
        };
        representations.push(rep);
    }
    Ok(Description {
        kind,
        label,
        representations,
    })
}

pub(super) fn decode_offers(value: Value) -> Result<Vec<Offer>, Error> {
    let mut map = expect_object(value, "discover")?;
    let offers_value = map
        .remove("offers")
        .ok_or_else(|| Error::Host("discover payload missing `offers`".into()))?;
    reject_extra(&map, "discover")?;
    let Value::Array(items) = offers_value else {
        return Err(Error::Host("discover `offers` must be an array".into()));
    };
    let mut offers = Vec::with_capacity(items.len());
    for item in items {
        let mut obj = expect_object(item, "offer")?;
        let offer = take_id(&mut obj, "offer")?;
        let title_key = take_string(&mut obj, "title_key")?;
        let availability = match take_string(&mut obj, "availability")?.as_str() {
            "enabled" => Availability::Enabled,
            "disabled" => Availability::Disabled,
            other => {
                return Err(Error::Host(format!("unknown offer availability `{other}`")));
            },
        };
        let representation = match obj.remove("representation") {
            None => None,
            Some(Value::String(rep)) => Some(rep),
            Some(_) => {
                return Err(Error::Host(
                    "offer `representation` must be a string".into(),
                ));
            },
        };
        reject_extra(&obj, "offer")?;
        offers.push(Offer {
            offer,
            title_key,
            availability,
            representation,
        });
    }
    Ok(offers)
}

pub(super) fn decode_snapshot(value: Value) -> Result<Snapshot, Error> {
    let mut map = expect_object(value, "snapshot")?;
    let op = take_id(&mut map, "op")?;
    let seq = take_decimal(&mut map, "seq")?;
    let state = parse_state(&take_string(&mut map, "state")?)?;
    let code = take_opt_id(&mut map, "code")?;
    let progress = take_opt_progress(&mut map)?;
    reject_extra(&map, "snapshot")?;
    Ok(Snapshot {
        op,
        seq,
        state,
        code,
        progress,
    })
}

pub(super) fn decode_watch(value: Value) -> Result<Watch, Error> {
    let mut map = expect_object(value, "watch")?;
    let subscription = take_id(&mut map, "subscription")?;
    let snapshot_value = map
        .remove("snapshot")
        .ok_or_else(|| Error::Host("watch payload missing `snapshot`".into()))?;
    reject_extra(&map, "watch")?;
    Ok(Watch {
        subscription,
        snapshot: decode_snapshot(snapshot_value)?,
    })
}

pub(super) fn decode_unwatch(value: Value) -> Result<bool, Error> {
    let mut map = expect_object(value, "unwatch")?;
    let closed = map
        .remove("closed")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| Error::Host("unwatch payload missing boolean `closed`".into()))?;
    reject_extra(&map, "unwatch")?;
    Ok(closed)
}

pub(super) fn decode_event(value: &Value) -> Result<Option<DesktopEvent>, Error> {
    let Some(obj) = value.as_object() else {
        return Ok(None);
    };
    let Some(raw_event) = obj.get("desktop_event") else {
        return Ok(None);
    };
    let mut map = expect_object(raw_event.clone(), "desktop_event")?;
    let version = map
        .remove("v")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| Error::Host("desktop_event missing integer version `v`".into()))?;
    if version != VERSION {
        return Err(Error::Host(format!(
            "unsupported desktop_event version `{version}`"
        )));
    }
    let subscription = take_id(&mut map, "subscription")?;
    let op = take_id(&mut map, "op")?;
    let seq = take_decimal(&mut map, "seq")?;
    let state = parse_state(&take_string(&mut map, "state")?)?;
    let code = take_opt_id(&mut map, "code")?;
    let progress = take_opt_progress(&mut map)?;
    reject_extra(&map, "desktop_event")?;
    Ok(Some(DesktopEvent {
        subscription,
        op,
        seq,
        state,
        code,
        progress,
    }))
}

fn expect_object(value: Value, name: &str) -> Result<Map<String, Value>, Error> {
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(Error::Host(format!("{name} payload must be a JSON object"))),
    }
}

fn reject_extra(map: &Map<String, Value>, name: &str) -> Result<(), Error> {
    if !map.is_empty() {
        return Err(Error::Host(format!("{name} payload has unknown fields")));
    }
    Ok(())
}

fn take_string(map: &mut Map<String, Value>, key: &str) -> Result<String, Error> {
    match map.remove(key) {
        Some(Value::String(s)) => Ok(s),
        _ => Err(Error::Host(format!("missing or invalid string `{key}`"))),
    }
}

fn take_id(map: &mut Map<String, Value>, key: &str) -> Result<String, Error> {
    let value = take_string(map, key)?;
    if !valid_id(&value) {
        return Err(Error::Host(format!("invalid identifier `{key}`")));
    }
    Ok(value)
}

fn take_opt_id(map: &mut Map<String, Value>, key: &str) -> Result<Option<String>, Error> {
    match map.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if valid_id(&s) => Ok(Some(s)),
        Some(_) => Err(Error::Host(format!("invalid optional identifier `{key}`"))),
    }
}

fn take_decimal(map: &mut Map<String, Value>, key: &str) -> Result<u64, Error> {
    let text = take_string(map, key)?;
    let parsed = text
        .parse::<u64>()
        .map_err(|_| Error::Host(format!("invalid decimal counter `{key}`")))?;
    if parsed.to_string() != text {
        return Err(Error::Host(format!(
            "non-canonical decimal counter `{key}`"
        )));
    }
    Ok(parsed)
}

fn take_opt_progress(map: &mut Map<String, Value>) -> Result<Option<u16>, Error> {
    match map.remove("progress") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let n = value
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .filter(|&n| n <= 1000)
                .ok_or_else(|| Error::Host("invalid `progress` permille".into()))?;
            Ok(Some(n))
        },
    }
}

fn parse_state(state: &str) -> Result<OperationState, Error> {
    match state {
        "accepted" => Ok(OperationState::Accepted),
        "running" => Ok(OperationState::Running),
        "completed" => Ok(OperationState::Completed),
        "failed" => Ok(OperationState::Failed),
        "cancelled" => Ok(OperationState::Cancelled),
        "unknown" => Ok(OperationState::Unknown),
        other => Err(Error::Host(format!("unknown operation state `{other}`"))),
    }
}

fn parse_strict_json(text: &str) -> Result<Value, Error> {
    let mut nodes = 0usize;
    let mut de = serde_json::Deserializer::from_str(text);
    let value = StrictSeed {
        depth: 0,
        nodes: &mut nodes,
    }
    .deserialize(&mut de)
    .map_err(|e| Error::Host(format!("malformed desktop JSON: {e}")))?;
    de.end()
        .map_err(|e| Error::Host(format!("trailing bytes in desktop JSON: {e}")))?;
    Ok(value)
}

struct StrictSeed<'a> {
    depth: usize,
    nodes: &'a mut usize,
}

impl StrictSeed<'_> {
    fn bump(&mut self) -> Result<(), String> {
        *self.nodes += 1;
        if *self.nodes > MAX_NODES {
            return Err("too many JSON values".into());
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for StrictSeed<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(mut self, deserializer: D) -> Result<Value, D::Error> {
        self.bump().map_err(serde::de::Error::custom)?;
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for StrictSeed<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a strict JSON value without duplicate keys")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Value, E> {
        serde_json::Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("non-finite JSON number"))
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }

    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        if self.depth >= MAX_DEPTH {
            return Err(serde::de::Error::custom("JSON nesting exceeds depth limit"));
        }
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(StrictSeed {
            depth: self.depth + 1,
            nodes: self.nodes,
        })? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        if self.depth >= MAX_DEPTH {
            return Err(serde::de::Error::custom("JSON nesting exceeds depth limit"));
        }
        let mut fields = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if fields.contains_key(&key) {
                return Err(serde::de::Error::custom(format!(
                    "duplicate JSON key `{key}`"
                )));
            }
            let value = map.next_value_seed(StrictSeed {
                depth: self.depth + 1,
                nodes: self.nodes,
            })?;
            fields.insert(key, value);
        }
        Ok(Value::Object(fields))
    }
}
