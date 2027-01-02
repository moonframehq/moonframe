//! What a connection is, as a service tells it and a window shows it.

use serde::{Deserialize, Serialize};

/// One account or source of data.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Connection {
    /// Its name within its service; never shown.
    pub id: String,
    /// What it gives: `calendar`, `mail`, `issues`. Two connections of one
    /// kind can stand in for each other.
    pub kind: String,
    pub title: String,
    /// Whose it is, such as an address.
    pub account: Option<String>,
    /// The name of an icon the app has.
    pub icon: String,
    /// `#rrggbb`; the app's own accent without one.
    pub color: Option<String>,
    pub state: State,
    /// Nothing in the app can change what it holds.
    pub read_only: bool,
    /// Whether it is on, for one the user can turn off and keep.
    pub on: Option<bool>,
    /// Every chat has it, with no question asked: it has no `readers`.
    pub everyone: bool,
    /// Signing in takes a form of the app's own, where it adds connections,
    /// and not [`Act::SignIn`].
    pub form: bool,
    /// Who asked to read it, allowed or not.
    pub readers: Vec<Reader>,
    /// More to say about it, in order.
    pub facts: Vec<Fact>,
    /// Settings only. Never publish an inventory to the app's mods.
    #[serde(skip)]
    pub tools: Option<crate::ToolSettings>,
}

impl Connection {
    pub fn new(id: &str, kind: &str, title: &str) -> Self {
        Self {
            id: id.to_owned(),
            kind: kind.to_owned(),
            title: title.to_owned(),
            icon: "link".to_owned(),
            ..Self::default()
        }
    }

    /// Whether the user added it, or it only could be.
    pub fn added(&self) -> bool {
        self.state != State::Available || !self.readers.is_empty()
    }

    /// How many may read it.
    pub fn allowed(&self) -> usize {
        self.readers.iter().filter(|reader| reader.allowed).count()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    // keep-sorted start
    /// It can be connected.
    #[default]
    Available,
    Connected,
    /// Why it does not work, in words for the user.
    Failed(String),
    /// It needs a sign-in: its own ran out, or it had none yet.
    SignIn,
    // keep-sorted end
}

/// Who reads a connection.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    /// The app's agents, as one.
    Agents,
    /// A part of the app, such as a window, by its name.
    Part(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reader {
    pub who: Who,
    pub allowed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub label: String,
    pub value: String,
}

impl Fact {
    pub fn new(label: &str, value: impl Into<String>) -> Self {
        Self {
            label: label.to_owned(),
            value: value.into(),
        }
    }
}

/// What the user does to a connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    // keep-sorted start
    /// Lets one reader read, or no longer.
    Allow {
        who: Who,
        allowed: bool,
    },
    Connect,
    /// Nobody reads it any more, and what the app keeps of it goes.
    Disconnect,
    SignIn,
    /// Turns one on or off that says whether it is ([`Connection::on`]).
    Turn(bool),
    // keep-sorted end
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A service may be a server: what it tells crosses as JSON.
    #[test]
    fn a_connection_crosses_as_json_and_needs_little() {
        let told = r#"{ "id": "1", "title": "Mail", "state": { "failed": "no network" },
            "readers": [{ "who": "agents", "allowed": true },
                        { "who": { "part": "window-7" }, "allowed": false }] }"#;
        let read: Connection = serde_json::from_str(told).unwrap();
        assert_eq!(read.state, State::Failed("no network".to_owned()));
        assert_eq!(read.allowed(), 1);
        let again = serde_json::to_string(&read).unwrap();
        assert_eq!(serde_json::from_str::<Connection>(&again).unwrap(), read);
    }
}
