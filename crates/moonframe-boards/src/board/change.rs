//! A change as its writer sends it, and why one is refused.

use {
    super::item::Fields,
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
};

/// Operations one change may hold: what it removes is kept for undo
/// (`MOST_GONE`). `board-data.luau` refuses a gesture of more.
pub const MOST_OPS: usize = 900;

/// What a writer wants done: all of it is, or none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// The writer's own name for it: sent twice, it is done once.
    pub id: String,
    /// Who writes: the user, or a chat.
    pub by: String,
    /// The revision its writer looked at.
    #[serde(default)]
    pub seen: u64,
    pub ops: Vec<Op>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub enum Op {
    // keep-sorted start block=yes
    /// Puts an item right after another, or first.
    Move {
        id: String,
        #[serde(default)]
        after: Option<String>,
    },
    /// Makes an item, or replaces a whole one: a field not given goes.
    Put {
        id: String,
        kind: String,
        #[serde(default)]
        fields: Fields,
        /// Last without one.
        #[serde(default)]
        after: Option<String>,
    },
    Remove {
        id: String,
    },
    /// Sets the fields given; `null` takes one away.
    Set {
        id: String,
        fields: Fields,
    },
    // keep-sorted end
}

/// Why a change was not made, and what is there now where that is why.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refused {
    pub why: String,
    pub now: Vec<Value>,
}

impl Refused {
    pub fn json(&self) -> Value {
        json!({ "error": self.why, "now": self.now })
    }
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self {
            why,
            now: Vec::new(),
        }
    }
}
