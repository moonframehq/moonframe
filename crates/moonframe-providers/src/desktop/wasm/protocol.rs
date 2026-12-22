//! Strict, bounded JSON v1 serialization for `desktop.objects` and
//! `desktop.actions` host-calls. Rejects duplicate keys at any nesting depth,
//! unknown fields, unsupported versions, invalid IDs and payloads over 64 KiB.

use {
    moonframe_core::Data,
    moonframe_desktop::{Error, RequestId, Sequence, Snapshot, State},
    serde::{
        Serialize,
        de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor},
    },
    serde_json::{Map, Value},
    std::{collections::BTreeMap, fmt},
};

pub const VERSION: u64 = 1;
/// Maximum control JSON payload size for desktop host-calls (64 KiB).
pub const CONTROL_LIMIT: usize = 64 * 1024;
/// Maximum JSON nesting depth shared by host and guest SDK parsers.
pub const MAX_DEPTH: usize = 16;
/// Maximum JSON value count shared by host and guest SDK parsers.
pub const MAX_NODES: usize = 8192;

pub(super) struct DescribeArgs {
    pub(super) object: String,
}

pub(super) struct DiscoverArgs {
    pub(super) object: String,
}

pub(super) struct InvokeArgs {
    pub(super) request: RequestId,
    pub(super) offer: String,
    pub(super) object: String,
}

pub(super) struct OpArgs {
    pub(super) op: String,
}

pub(super) struct WatchArgs {
    pub(super) op: String,
    pub(super) after: Sequence,
}

pub(super) struct UnwatchArgs {
    pub(super) subscription: String,
}

#[derive(Serialize)]
pub(super) struct DescriptionPayload {
    pub(super) kind: String,
    pub(super) label: String,
    pub(super) representations: Vec<String>,
}

#[derive(Serialize)]
pub(super) struct DiscoverPayload {
    pub(super) offers: Vec<OfferPayload>,
}

#[derive(Serialize)]
pub(super) struct OfferPayload {
    pub(super) offer: String,
    pub(super) title_key: String,
    pub(super) availability: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) representation: Option<String>,
}

#[derive(Serialize)]
pub(super) struct SnapshotPayload {
    pub(super) op: String,
    pub(super) seq: String,
    pub(super) state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) code: Option<Error>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) progress: Option<u16>,
}

impl SnapshotPayload {
    pub(super) fn from_snapshot(op: String, snapshot: &Snapshot) -> Self {
        Self {
            op,
            seq: snapshot.seq.to_string(),
            state: snapshot.state,
            code: snapshot.code,
            progress: snapshot.progress,
        }
    }
}

#[derive(Serialize)]
pub(super) struct WatchPayload {
    pub(super) subscription: String,
    pub(super) snapshot: SnapshotPayload,
}

#[derive(Serialize)]
pub(super) struct UnwatchPayload {
    pub(super) closed: bool,
}

#[derive(Serialize)]
struct OkEnvelope<T> {
    v: u64,
    ok: bool,
    value: T,
}

#[derive(Serialize)]
struct ErrEnvelope {
    v: u64,
    ok: bool,
    code: &'static str,
}

pub(super) fn ok_json<T: Serialize>(value: T) -> Result<String, String> {
    let text = serde_json::to_string(&OkEnvelope {
        v: VERSION,
        ok: true,
        value,
    })
    .map_err(|e| format!("cannot encode desktop response: {e}"))?;
    if text.len() > CONTROL_LIMIT {
        return Err(format!(
            "desktop host-call response exceeds {CONTROL_LIMIT} bytes"
        ));
    }
    validate_strict_json(&text)
        .map_err(|e| format!("desktop host-call response exceeds JSON limits: {e}"))?;
    Ok(text)
}

fn validate_strict_json(text: &str) -> Result<Value, String> {
    let mut nodes = 0usize;
    let mut de = serde_json::Deserializer::from_str(text);
    let value = StrictSeed {
        depth: 0,
        nodes: &mut nodes,
    }
    .deserialize(&mut de)
    .map_err(|e| e.to_string())?;
    de.end().map_err(|e| e.to_string())?;
    Ok(value)
}

pub(super) fn err_json(code: Error) -> Result<String, String> {
    serde_json::to_string(&ErrEnvelope {
        v: VERSION,
        ok: false,
        code: code.code(),
    })
    .map_err(|e| format!("cannot encode desktop error: {e}"))
}

pub(super) fn valid_id(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

fn parse_decimal(value: &str) -> Option<u64> {
    let parsed = value.parse::<u64>().ok()?;
    (parsed.to_string() == value).then_some(parsed)
}

fn state_str(state: State) -> &'static str {
    match state {
        State::Accepted => "accepted",
        State::Running => "running",
        State::Completed => "completed",
        State::Failed => "failed",
        State::Cancelled => "cancelled",
        State::Unknown => "unknown",
    }
}

pub(super) fn desktop_event_data(subscription: &str, op: &str, snapshot: &Snapshot) -> Data {
    let mut fields = BTreeMap::from([
        ("v".to_owned(), Data::Integer(VERSION as i64)),
        (
            "subscription".to_owned(),
            Data::String(subscription.to_owned()),
        ),
        ("op".to_owned(), Data::String(op.to_owned())),
        ("seq".to_owned(), Data::String(snapshot.seq.to_string())),
        (
            "state".to_owned(),
            Data::String(state_str(snapshot.state).to_owned()),
        ),
    ]);
    if let Some(code) = snapshot.code {
        fields.insert("code".to_owned(), Data::String(code.code().to_owned()));
    }
    if let Some(progress) = snapshot.progress {
        fields.insert("progress".to_owned(), Data::Integer(i64::from(progress)));
    }
    Data::Map(BTreeMap::from([(
        crate::capability::DESKTOP_EVENT_KEY.to_owned(),
        Data::Map(fields),
    )]))
}

pub(super) fn parse_describe(args: &str) -> Result<DescribeArgs, Error> {
    let mut map = parse_strict_v1(args)?;
    check_exact_keys(&map, &["object"])?;
    Ok(DescribeArgs {
        object: take_id(&mut map, "object")?,
    })
}

pub(super) fn parse_discover(args: &str) -> Result<DiscoverArgs, Error> {
    let mut map = parse_strict_v1(args)?;
    check_exact_keys(&map, &["object"])?;
    Ok(DiscoverArgs {
        object: take_id(&mut map, "object")?,
    })
}

pub(super) fn parse_invoke(args: &str) -> Result<InvokeArgs, Error> {
    let mut map = parse_strict_v1(args)?;
    check_exact_keys(&map, &["request", "offer", "object"])?;
    let request = RequestId::new(take_id(&mut map, "request")?)?;
    Ok(InvokeArgs {
        request,
        offer: take_id(&mut map, "offer")?,
        object: take_id(&mut map, "object")?,
    })
}

pub(super) fn parse_op(args: &str) -> Result<OpArgs, Error> {
    let mut map = parse_strict_v1(args)?;
    check_exact_keys(&map, &["op"])?;
    Ok(OpArgs {
        op: take_id(&mut map, "op")?,
    })
}

pub(super) fn parse_watch(args: &str) -> Result<WatchArgs, Error> {
    let mut map = parse_strict_v1(args)?;
    check_exact_keys(&map, &["op", "after"])?;
    let op = take_id(&mut map, "op")?;
    let after = map
        .remove("after")
        .and_then(|v| v.as_str().and_then(parse_decimal))
        .ok_or(Error::Invalid)?;
    Ok(WatchArgs { op, after })
}

pub(super) fn parse_unwatch(args: &str) -> Result<UnwatchArgs, Error> {
    let mut map = parse_strict_v1(args)?;
    check_exact_keys(&map, &["subscription"])?;
    Ok(UnwatchArgs {
        subscription: take_id(&mut map, "subscription")?,
    })
}

pub(super) fn parse_strict_v1(text: &str) -> Result<Map<String, Value>, Error> {
    if text.len() > CONTROL_LIMIT {
        return Err(Error::TooLarge);
    }
    let mut nodes = 0usize;
    let mut de = serde_json::Deserializer::from_str(text);
    let value = StrictSeed {
        depth: 0,
        nodes: &mut nodes,
    }
    .deserialize(&mut de)
    .map_err(|_| Error::Invalid)?;
    de.end().map_err(|_| Error::Invalid)?;
    let Value::Object(mut map) = value else {
        return Err(Error::Invalid);
    };
    let version = map
        .remove("v")
        .and_then(|v| v.as_u64())
        .ok_or(Error::Invalid)?;
    if version != VERSION {
        return Err(Error::Unsupported);
    }
    Ok(map)
}

fn check_exact_keys(map: &Map<String, Value>, allowed: &[&str]) -> Result<(), Error> {
    if map.len() != allowed.len() || map.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(Error::Invalid);
    }
    Ok(())
}

fn take_id(map: &mut Map<String, Value>, key: &str) -> Result<String, Error> {
    let Value::String(value) = map.remove(key).ok_or(Error::Invalid)? else {
        return Err(Error::Invalid);
    };
    if !valid_id(&value) {
        return Err(Error::Invalid);
    }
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
        f.write_str("a strict JSON value without duplicate object keys")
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
