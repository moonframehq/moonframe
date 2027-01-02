//! One thing that happened, in the shape every connector turns its service's
//! words into.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// A run failed.
    Fail,
    /// An alert fires.
    Fire,
    /// A run passed, or an alert cleared.
    Ok,
    /// It started, and has no end yet.
    Run,
    /// Said for the record: it starts and clears nothing.
    Info,
}

impl State {
    pub fn is_bad(self) -> bool {
        matches!(self, Self::Fail | Self::Fire)
    }
}

/// How an event was heard.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Heard {
    /// The service sent it as it happened.
    #[default]
    Push,
    /// It was asked for, to fill in what a push may have missed.
    Pull,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Event {
    /// The same for the same happening however often and whichever way it is
    /// heard: what makes hearing it twice harmless. Once kept it begins with
    /// its source ([`kept_as`]), as two services may number theirs alike.
    pub id: String,
    /// The source it came through.
    pub source: String,
    /// When it happened, in seconds since 1970.
    pub at: u64,
    /// When the service last said so: a firing alert is said again and again.
    pub seen: u64,
    pub state: State,
    /// What is watched: a repository's workflow on a branch, an alert rule.
    /// Its newest event says how it stands.
    pub thing: String,
    /// `thing` in words.
    pub title: String,
    /// Which of several is meant, as one computer of a rule's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// Which one exactly, where several may share the name `member` gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// `value` is out of a hundred.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub percent: bool,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// How often the service said it.
    #[serde(default = "once")]
    pub times: u32,
    /// After this it is no longer held against its thing: a branch nobody
    /// pushes to again never passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    #[serde(default)]
    pub heard: Heard,
}

/// The id an event of `source` is kept under.
pub fn kept_as(source: &str, id: &str) -> String {
    format!("{source}#{id}")
}

fn once() -> u32 {
    1
}

impl Event {
    pub fn new(id: impl Into<String>, at: u64, state: State, thing: impl Into<String>) -> Self {
        let thing = thing.into();
        Self {
            id: id.into(),
            source: String::new(),
            at,
            seen: at,
            state,
            title: thing.clone(),
            thing,
            member: None,
            key: None,
            value: None,
            percent: false,
            text: String::new(),
            url: None,
            times: 1,
            until: None,
            heard: Heard::Push,
        }
    }

    /// What tells it from its thing's others.
    pub fn who(&self) -> Option<&str> {
        self.key.as_deref().or(self.member.as_deref())
    }
}
