//! An item: a kind and fields, each of which knows when it was last written
//! and by whom.

use {
    serde::{Deserialize, Serialize},
    serde_json::{Map, Value, json},
    std::collections::BTreeMap,
};

pub type Fields = BTreeMap<String, Value>;

/// What an item has besides its fields, kept as they are so that a clash and
/// an undo treat all alike. No field's name has a `#`.
pub(crate) const KIND: &str = "#kind";
pub(crate) const ORDER: &str = "#order";
/// True while the item is there; a removed one is kept for undo.
pub(crate) const THERE: &str = "#there";

/// One value, and the write it is from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Slot {
    pub(crate) value: Value,
    /// The revision that last wrote it, an undo's too.
    pub(crate) revision: u64,
    pub(crate) by: String,
    /// The revision whose value it is: an undo brings back the value and the
    /// mark it had, which is how the undo before it knows its own.
    pub(crate) mark: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Item {
    pub(crate) slots: BTreeMap<String, Slot>,
    /// The last revision that changed any of it.
    pub(crate) revision: u64,
}

impl Item {
    pub(crate) fn value(&self, name: &str) -> &Value {
        self.slots
            .get(name)
            .map_or(&Value::Null, |slot| &slot.value)
    }

    /// A value that is a text; empty when it is not.
    pub(crate) fn text(&self, name: &str) -> &str {
        self.value(name).as_str().unwrap_or_default()
    }

    pub(crate) fn there(&self) -> bool {
        self.value(THERE) == &Value::Bool(true)
    }

    pub(crate) fn kind(&self) -> &str {
        self.text(KIND)
    }

    pub(crate) fn order(&self) -> &str {
        self.text(ORDER)
    }

    /// The fields that are set.
    pub(crate) fn fields(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.slots
            .iter()
            .filter(|(name, slot)| !name.starts_with('#') && !slot.value.is_null())
            .map(|(name, slot)| (name.as_str(), &slot.value))
    }

    /// The newest write of it by anyone but `by`.
    pub(crate) fn others(&self, by: &str) -> u64 {
        self.slots
            .values()
            .filter(|slot| slot.by != by)
            .map(|slot| slot.revision)
            .max()
            .unwrap_or_default()
    }

    /// Who wrote any of it last.
    pub(crate) fn by(&self) -> &str {
        self.slots
            .values()
            .max_by_key(|slot| slot.revision)
            .map_or("", |slot| &slot.by)
    }

    /// As readers get it.
    pub(crate) fn shown(&self, id: &str) -> Value {
        let fields: Map<String, Value> = self
            .fields()
            .map(|(name, value)| (name.to_owned(), value.clone()))
            .collect();
        json!({
            "id": id, "kind": self.kind(), "order": self.order(), "by": self.by(), "fields": fields,
        })
    }
}

/// Whether `id` can name an item or a board: letters, digits, `-` and `_`.
pub(crate) fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
