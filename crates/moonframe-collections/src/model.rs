//! Bounded, validated record types for `moonframe-collections`.

use {
    serde::{Deserialize, Serialize},
    serde_json::{Map, Value},
};

/// Maximum serialized UTF-8 byte length of a record's `data` JSON object.
pub const MAX_DATA_BYTES: usize = 64 * 1024;
/// Maximum records stored in a single namespace.
pub const MAX_RECORDS_PER_NAMESPACE: usize = 10_000;
/// Maximum items returned in a single watch push or list reply.
pub const MAX_PUBLISH_ITEMS: usize = 250;
/// Maximum per-record `data` size embedded inline in a watch summary (larger
/// records omit `data` in watch summaries and set `data_omitted = true`; full
/// data is always returned by `get`).
pub const MAX_SUMMARY_DATA_BYTES: usize = 4 * 1024;
/// Total `data` byte budget across all items in one watch push so publishes
/// stay comfortably below the 1 MiB provider payload limit.
pub const MAX_WATCH_DATA_BUDGET: usize = 256 * 1024;
/// Maximum JSON values allowed across a single watch/list publish payload,
/// leaving headroom below `moonframe_providers`'s 10,000-value cap.
pub const MAX_WATCH_VALUE_BUDGET: usize = 8_000;
/// Maximum JSON values allowed inside a single record's `data` object.
pub const MAX_DATA_VALUES: usize = 8_000;
/// Maximum JSON nesting depth allowed inside a record's `data` object so the
/// surrounding publish envelope (`collections -> items -> [i] -> data`) stays
/// well within `moonframe_providers`'s 16-level nesting limit.
pub const MAX_SUMMARY_DATA_DEPTH: usize = 10;

const MAX_NAMESPACE: usize = 64;
const MAX_KIND: usize = 40;
const MAX_ID: usize = 80;
const MAX_TITLE: usize = 200;
const MAX_STATUS: usize = 40;
const MAX_TAGS: usize = 16;
const MAX_TAG_LEN: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub namespace: String,
    pub id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub data: Value,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub data_omitted: bool,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Put {
    pub kind: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub parent: Option<String>,
    pub title: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "empty_object")]
    pub data: Value,
}

fn deserialize_nullable<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(deserializer)?))
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_nullable")]
    pub parent: Option<Option<String>>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "deserialize_nullable")]
    pub status: Option<Option<String>>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub data: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    pub kinds: Vec<String>,
    pub kind: Option<String>,
    pub parent: Option<String>,
    pub status: Option<String>,
    pub query: Option<String>,
    pub limit: Option<usize>,
}

impl Query {
    pub fn effective_kinds(&self) -> Vec<String> {
        let mut out = self.kinds.clone();
        if let Some(kind) = &self.kind
            && !kind.is_empty()
            && !out.contains(kind)
        {
            out.push(kind.clone());
        }
        out
    }

    pub fn effective_limit(&self) -> usize {
        self.limit
            .unwrap_or(MAX_PUBLISH_ITEMS)
            .clamp(1, MAX_PUBLISH_ITEMS)
    }
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

pub fn validate_namespace(namespace: &str) -> Result<(), String> {
    if namespace.is_empty() || namespace.len() > MAX_NAMESPACE {
        return Err(format!("namespace must be 1–{MAX_NAMESPACE} characters"));
    }
    let bytes = namespace.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Err("namespace must start with a lowercase letter or digit".into());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return Err("namespace may hold only a-z, 0-9, '-' and '_'".into());
    }
    Ok(())
}

/// Validates either a mod/shared namespace or a chat window's private
/// `chat:window-<digits>` storage namespace.
pub(crate) fn validate_storage_namespace(namespace: &str) -> Result<(), String> {
    if let Some(window) = namespace.strip_prefix("chat:")
        && crate::agents::is_window(window)
    {
        return Ok(());
    }
    validate_namespace(namespace)
}

pub fn validate_kind(kind: &str) -> Result<(), String> {
    if kind.is_empty() || kind.len() > MAX_KIND {
        return Err(format!("kind must be 1–{MAX_KIND} characters"));
    }
    let bytes = kind.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Err("kind must start with a lowercase letter or digit".into());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return Err("kind may hold only a-z, 0-9, '-' and '_'".into());
    }
    Ok(())
}

pub fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_ID {
        return Err(format!("id must be 1–{MAX_ID} characters"));
    }
    let bytes = id.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() {
        return Err("id must start with an ASCII letter or digit".into());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        return Err("id holds an unsupported character".into());
    }
    Ok(())
}

pub fn validate_title(title: &str) -> Result<(), String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err("title must not be empty".into());
    }
    if title.chars().count() > MAX_TITLE {
        return Err(format!("title must be at most {MAX_TITLE} characters"));
    }
    if title.chars().any(|c| c.is_control() && c != '\t') {
        return Err("title must be a single line without control characters".into());
    }
    Ok(())
}

pub fn validate_status(status: &str) -> Result<(), String> {
    if status.is_empty() || status.chars().count() > MAX_STATUS {
        return Err(format!("status must be 1–{MAX_STATUS} characters"));
    }
    if status.chars().any(char::is_control) {
        return Err("status holds a control character".into());
    }
    Ok(())
}

pub fn validate_tags(tags: &[String]) -> Result<Vec<String>, String> {
    if tags.len() > MAX_TAGS {
        return Err(format!("at most {MAX_TAGS} tags per record"));
    }
    let mut out = Vec::with_capacity(tags.len());
    for tag in tags {
        let trimmed = tag.trim();
        if trimmed.is_empty() || trimmed.chars().count() > MAX_TAG_LEN {
            return Err(format!("each tag must be 1–{MAX_TAG_LEN} characters"));
        }
        if trimmed.chars().any(char::is_control) {
            return Err("tag holds a control character".into());
        }
        if !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_owned());
        }
    }
    Ok(out)
}

/// Counts JSON values in `value`, returning `None` if nesting exceeds
/// `max_depth` or the cumulative value count exceeds `max_values`.
fn measure_json(value: &Value, depth: usize, max_depth: usize, max_values: usize) -> Option<usize> {
    if depth > max_depth || max_values == 0 {
        return None;
    }
    let mut count = 1usize;
    match value {
        Value::Array(items) => {
            for item in items {
                let sub = measure_json(item, depth + 1, max_depth, max_values - count)?;
                count += sub;
            }
        },
        Value::Object(map) => {
            for child in map.values() {
                let sub = measure_json(child, depth + 1, max_depth, max_values - count)?;
                count += sub;
            }
        },
        _ => {},
    }
    Some(count)
}

pub fn validate_data(data: &Value) -> Result<String, String> {
    if !data.is_object() {
        return Err("data must be a JSON object".into());
    }
    if measure_json(data, 0, MAX_SUMMARY_DATA_DEPTH, MAX_DATA_VALUES).is_none() {
        return Err(format!(
            "data exceeds the {MAX_DATA_VALUES}-value or {MAX_SUMMARY_DATA_DEPTH}-level nesting limit"
        ));
    }
    let encoded = serde_json::to_string(data).map_err(|e| format!("invalid data: {e}"))?;
    if encoded.len() > MAX_DATA_BYTES {
        return Err(format!(
            "data exceeds the {} KiB limit",
            MAX_DATA_BYTES / 1024
        ));
    }
    Ok(encoded)
}

/// Converts records into bounded summaries for a watch push, keeping total
/// embedded `data` bytes within [`MAX_WATCH_DATA_BUDGET`] and total JSON
/// values/nesting within [`MAX_WATCH_VALUE_BUDGET`] and
/// [`MAX_SUMMARY_DATA_DEPTH`] so provider `from_json` conversion never fails.
pub fn summarize(records: Vec<Record>) -> (Vec<Summary>, bool) {
    let mut byte_budget = MAX_WATCH_DATA_BUDGET;
    let base_values: usize = 16 + records.iter().map(|r| 10 + r.tags.len()).sum::<usize>();
    let mut value_budget = MAX_WATCH_VALUE_BUDGET.saturating_sub(base_values);
    let mut truncated = false;
    let mut out = Vec::with_capacity(records.len());
    for record in records {
        let encoded_len = serde_json::to_string(&record.data)
            .map(|s| s.len())
            .unwrap_or(MAX_DATA_BYTES);
        let value_count = if encoded_len <= MAX_SUMMARY_DATA_BYTES && encoded_len <= byte_budget {
            measure_json(&record.data, 0, MAX_SUMMARY_DATA_DEPTH, value_budget)
        } else {
            None
        };
        let (data, data_omitted) = match value_count {
            Some(count) => {
                byte_budget -= encoded_len;
                value_budget -= count;
                (Some(record.data), false)
            },
            None => {
                truncated = true;
                (None, true)
            },
        };
        out.push(Summary {
            id: record.id,
            kind: record.kind,
            parent: record.parent,
            title: record.title,
            status: record.status,
            tags: record.tags,
            data,
            data_omitted,
            updated_at: record.updated_at,
        });
    }
    (out, truncated)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json};

    #[test]
    fn patch_serde_distinguishes_omitted_null_and_value() {
        let omitted: Patch = serde_json::from_value(json!({ "id": "r1" })).unwrap();
        assert_eq!(omitted.parent, None);
        assert_eq!(omitted.status, None);

        let cleared: Patch =
            serde_json::from_value(json!({ "id": "r1", "parent": null, "status": null })).unwrap();
        assert_eq!(cleared.parent, Some(None));
        assert_eq!(cleared.status, Some(None));

        let set: Patch =
            serde_json::from_value(json!({ "id": "r1", "parent": "p1", "status": "done" }))
                .unwrap();
        assert_eq!(set.parent, Some(Some("p1".to_owned())));
        assert_eq!(set.status, Some(Some("done".to_owned())));
    }
}
