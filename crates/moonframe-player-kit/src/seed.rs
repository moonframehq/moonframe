//! The values an app first opens with: each part of its window, by its key
//! relative to the window (`#shown/record-views#deals`).

use {
    serde::{
        Deserialize, Deserializer,
        de::{MapAccess, Visitor},
    },
    serde_json::Value,
    std::{collections::BTreeMap, fmt},
};

/// The largest seed read or written.
pub const MAX_SEED: usize = 1 << 20;

/// Checked: every key names a part and none holds a linked board.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seed(BTreeMap<String, Value>);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SeedError {
    #[error("the saved values are larger than {MAX_SEED} bytes")]
    TooLarge,
    #[error("the saved values are not a map of the window's parts")]
    Malformed,
    #[error("`{0}` does not name a part of the window")]
    Key(String),
    #[error(
        "`{0}` shows a linked board, which a Mac app cannot hold; export without saved values, or \
         replace the board with data of the window's own"
    )]
    LinkedBoard(String),
}

impl Seed {
    pub fn parse(bytes: &[u8]) -> Result<Self, SeedError> {
        if bytes.len() > MAX_SEED {
            return Err(SeedError::TooLarge);
        }
        let Parts(parts) = serde_json::from_slice(bytes).map_err(|_| SeedError::Malformed)?;
        Self::new(parts)
    }

    pub fn new(parts: impl IntoIterator<Item = (String, Value)>) -> Result<Self, SeedError> {
        let mut checked = BTreeMap::new();
        for (key, value) in parts {
            if !(key.is_empty() || key.starts_with(['#', '/'])) {
                return Err(SeedError::Key(key));
            }
            if links_board(&key, &value) {
                return Err(SeedError::LinkedBoard(key));
            }
            if checked.insert(key.clone(), value).is_some() {
                return Err(SeedError::Key(key));
            }
        }
        Ok(Self(checked))
    }

    pub fn parts(&self) -> &BTreeMap<String, Value> {
        &self.0
    }
}

/// The parts as they are written. A map would keep the last of two that have
/// one key, and say nothing.
struct Parts(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Parts {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Each;
        impl<'de> Visitor<'de> for Each {
            type Value = Parts;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map of parts")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Parts, A::Error> {
                let mut parts = Vec::new();
                while let Some(part) = map.next_entry()? {
                    parts.push(part);
                }
                Ok(Parts(parts))
            }
        }
        from.deserialize_map(Each)
    }
}

/// Only `diagram-board` owns these fields: another part may call its own
/// field `sent` or `board`.
fn links_board(key: &str, value: &Value) -> bool {
    let named = key
        .rsplit('/')
        .next()
        .is_some_and(|name| name.starts_with("diagram-board#"));
    let holds = |field: &str| value.get(field).is_some_and(|held| !held.is_null());
    named && (holds("board") || holds("sent"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json};

    fn seed(value: Value) -> Result<Seed, SeedError> {
        Seed::parse(&serde_json::to_vec(&value).unwrap())
    }

    #[test]
    fn a_linked_board_is_refused_wherever_it_is() {
        for part in [
            json!({ "board": "b1" }),
            json!({ "sent": { "board": "b1", "items": "[]" } }),
            json!({ "board": "b1", "sent": { "board": "b1", "items": "[]" } }),
        ] {
            let key = "#shown/tabs#old/diagram-board#plan";
            assert_eq!(
                seed(json!({ key: part })),
                Err(SeedError::LinkedBoard(key.to_owned()))
            );
        }
    }

    #[test]
    fn other_parts_keep_their_own_fields() {
        let kept = seed(json!({
            "#shown/mail-list#in": { "sent": [1, 2], "board": "x" },
            "#shown/diagram-board#local": { "items": "[]" },
            "": {},
        }));
        assert_eq!(kept.unwrap().parts().len(), 3);
    }

    #[test]
    fn what_is_not_a_map_of_parts_is_refused() {
        assert_eq!(seed(json!([1])), Err(SeedError::Malformed));
        assert_eq!(
            seed(json!({ "mod:x": {} })),
            Err(SeedError::Key("mod:x".to_owned()))
        );
        assert_eq!(
            Seed::parse(br##"{"#shown":1,"#shown":2}"##),
            Err(SeedError::Key("#shown".to_owned()))
        );
    }
}
