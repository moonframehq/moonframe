//! A source: a service the user connected, and how it is heard.

use {
    crate::event::Event,
    serde::{Deserialize, Serialize},
    serde_json::Value,
    std::collections::BTreeSet,
};

/// The services there are connectors for, one module of [`crate::kinds`] each.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    // keep-sorted start
    Cloudflare,
    Github,
    Grafana,
    Ntfy,
    Webhook,
    // keep-sorted end
}

/// The way a service's pushes get here.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    /// A topic of an ntfy server, which keeps messages for some hours.
    Ntfy,
    /// Sheprd's relay, which keeps nothing but takes any amount.
    Relay,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Source {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub via: Via,
    /// GitHub's repositories, `owner/name`.
    #[serde(default)]
    pub repos: Vec<String>,
    /// Grafana's address, for reading back.
    #[serde(default)]
    pub base: Option<String>,
    /// Cloudflare's account id.
    #[serde(default)]
    pub account: Option<String>,
    /// The ntfy server, a host name.
    #[serde(default = "ntfy")]
    pub server: String,
    /// When the user connected it.
    #[serde(default)]
    pub added: u64,
    /// All until then was read back.
    #[serde(default)]
    pub caught_up: u64,
    /// The newest push heard.
    #[serde(default)]
    pub heard: u64,
    /// When pushes were last known to get here.
    #[serde(default)]
    pub alive: u64,
}

/// The source of what the app's own mods say.
pub const LOCAL: &str = "local";

pub fn ntfy() -> String {
    "ntfy.sh".to_owned()
}

/// What of a source is a secret: kept in the keyring, never published but as
/// the address the user asked to set up.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Private {
    /// The ntfy topic: who knows it reads and writes it.
    pub topic: String,
    /// The end of its address on the relay.
    pub hook: String,
    /// What the service signs with, or sends along.
    pub secret: String,
    /// Reads the service back.
    #[serde(default)]
    pub token: Option<String>,
}

/// One request of reading a service back. `step` comes back with its answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub step: String,
    pub url: String,
    /// Sent with the source's token.
    pub signed: bool,
}

/// What an answer to an [`Ask`] gave.
#[derive(Debug, Default)]
pub struct Pulled {
    pub events: Vec<Event>,
    /// Ids of events to take out, as a run that was skipped after all.
    pub gone: Vec<String>,
    /// All the service holds as wrong, by thing and which of several, when it told.
    pub active: Option<BTreeSet<(String, Option<String>)>>,
    pub next: Option<Ask>,
    /// The service had more than is read at once.
    pub cut: bool,
}

/// What reading back starts from.
pub struct Since<'a> {
    pub source: &'a Source,
    /// Read from here on.
    pub from: u64,
    pub now: u64,
    /// A token is sent along.
    pub signed: bool,
    /// Ids of runs to ask after by name: started, or failed and maybe run again.
    pub chase: Vec<String>,
}

pub fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

/// `text` on one line, its first `most` characters.
pub fn short(text: &str, most: usize) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let line = words.join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let cut: String = line.chars().take(most.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}
