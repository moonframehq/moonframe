//! What changed between two JSON values. Lists are matched from both ends, and
//! what is left between by place, which suits those a window shows: rows are
//! added at an end, and the last one grows.

use {
    serde::{Deserialize, Serialize},
    serde_json::{Map, Value},
    std::fmt,
};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Patch {
    /// The whole value.
    #[serde(rename = "=")]
    Set(Value),
    /// Put after the text there.
    #[serde(rename = "+")]
    Append(String),
    /// Fields that changed, and those gone.
    #[serde(rename = "m")]
    Map {
        #[serde(rename = "s", default, skip_serializing_if = "Map::is_empty")]
        added: Map<String, Value>,
        #[serde(rename = "c", default, skip_serializing_if = "Vec::is_empty")]
        changed: Vec<(String, Patch)>,
        #[serde(rename = "x", default, skip_serializing_if = "Vec::is_empty")]
        gone: Vec<String>,
    },
    /// Items that changed in place; then, from an index, how many to drop and
    /// what to put there.
    #[serde(rename = "l")]
    List(Vec<(usize, Patch)>, usize, usize, Vec<Value>),
}

/// A patch for another value than the one it was given.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mismatch;

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a change to something the log never told of")
    }
}

impl std::error::Error for Mismatch {}

/// What makes `new` of `old`; `None` when they are the same.
pub fn diff(old: &Value, new: &Value) -> Option<Patch> {
    if old == new {
        return None;
    }
    Some(match (old, new) {
        (Value::String(old), Value::String(new)) if !old.is_empty() && new.starts_with(old) => {
            Patch::Append(new[old.len()..].to_owned())
        },
        (Value::Object(old), Value::Object(new)) => fields(old, new),
        (Value::Array(old), Value::Array(new)) => items(old, new),
        _ => Patch::Set(new.clone()),
    })
}

fn fields(old: &Map<String, Value>, new: &Map<String, Value>) -> Patch {
    let (mut added, mut changed) = (Map::new(), Vec::new());
    for (key, value) in new {
        match old.get(key) {
            None => {
                added.insert(key.clone(), value.clone());
            },
            Some(before) => match diff(before, value) {
                None => {},
                Some(Patch::Set(value)) => {
                    added.insert(key.clone(), value);
                },
                Some(patch) => changed.push((key.clone(), patch)),
            },
        }
    }
    let gone = old
        .keys()
        .filter(|key| !new.contains_key(*key))
        .cloned()
        .collect();
    Patch::Map {
        added,
        changed,
        gone,
    }
}

/// What tells an item from another one in its place.
fn identity(value: &Value) -> Option<&Value> {
    value.get("key").or_else(|| value.get("id"))
}

fn items(old: &[Value], new: &[Value]) -> Patch {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[start..], &new[start..]);
    let same_end = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old, new) = (&old[..old.len() - same_end], &new[..new.len() - same_end]);
    let paired = old
        .iter()
        .zip(new)
        .take_while(|(a, b)| identity(a) == identity(b))
        .count();
    let changed = old
        .iter()
        .zip(new)
        .take(paired)
        .enumerate()
        .filter_map(|(index, (a, b))| Some((start + index, diff(a, b)?)))
        .collect();
    Patch::List(
        changed,
        start + paired,
        old.len() - paired,
        new[paired..].to_vec(),
    )
}

/// Makes the change in `value`.
pub fn apply(value: &mut Value, patch: Patch) -> Result<(), Mismatch> {
    match (patch, value) {
        (Patch::Set(new), value) => *value = new,
        (Patch::Append(more), Value::String(text)) => text.push_str(&more),
        (
            Patch::Map {
                added,
                changed,
                gone,
            },
            Value::Object(fields),
        ) => {
            for (key, patch) in changed {
                apply(fields.get_mut(&key).ok_or(Mismatch)?, patch)?;
            }
            for key in gone {
                fields.remove(&key);
            }
            fields.extend(added);
        },
        (Patch::List(changed, at, drop, put), Value::Array(items)) => {
            for (index, patch) in changed {
                apply(items.get_mut(index).ok_or(Mismatch)?, patch)?;
            }
            let end = at.checked_add(drop).ok_or(Mismatch)?;
            if end > items.len() {
                return Err(Mismatch);
            }
            items.splice(at..end, put);
        },
        _ => return Err(Mismatch),
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json};

    /// Whether the change from one to the other survives being written down.
    fn survives(old: &Value, new: &Value) -> usize {
        let Some(patch) = diff(old, new) else {
            assert_eq!(old, new);
            return 0;
        };
        let text = serde_json::to_string(&patch).unwrap();
        let mut value = old.clone();
        apply(&mut value, serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(&value, new);
        text.len()
    }

    #[test]
    fn every_change_can_be_made_again() {
        let values = [
            json!(null),
            json!(1),
            json!(1.5),
            json!(""),
            json!("é"),
            json!("été"),
            json!([]),
            json!({}),
            json!([1, 2, 3]),
            json!([2, 3]),
            json!([1, 9, 3, 4]),
            json!([{"id": 1, "t": "a"}, {"id": 2, "t": "b"}]),
            json!([{"id": 2, "t": "b"}, {"id": 1, "t": "a"}]),
            json!([{"id": 0}, {"id": 1, "t": "ab"}, {"id": 2, "t": "b", "u": null}]),
            json!({"a": 1, "b": {"c": [1]}}),
            json!({"b": {"c": [1, 2], "d": null}}),
        ];
        for old in &values {
            for new in &values {
                survives(old, new);
            }
        }
    }

    #[test]
    fn a_growing_answer_costs_only_what_grew() {
        let rows = |text: &str| {
            let mut rows: Vec<Value> = (0..200)
                .map(|n| json!({"key": n, "text": "x".repeat(200)}))
                .collect();
            rows.push(json!({"key": 200, "text": text}));
            json!({ "chats": [{"id": "a", "view": {"rows": rows}}] })
        };
        let long = "word ".repeat(400);
        let cost = survives(&rows(&long), &rows(&format!("{long}more")));
        assert!(cost < 200, "{cost} bytes");
    }

    #[test]
    fn a_change_to_something_else_is_refused() {
        let patch = diff(&json!([1, 2]), &json!([1, 2, 3])).unwrap();
        assert_eq!(apply(&mut json!([]), patch), Err(Mismatch));
        assert_eq!(
            apply(&mut json!(1), Patch::Append("x".into())),
            Err(Mismatch)
        );
    }
}
