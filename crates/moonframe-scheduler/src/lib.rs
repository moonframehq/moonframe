//! One durable, user-owned scheduler. Only the store thread touches SQLite.
#[cfg(unix)]
use {
    anyhow::{Context, Result, bail, ensure},
    chrono::{DateTime, SecondsFormat, Utc},
    rusqlite::{Connection, OptionalExtension, params},
    serde_json::{Value as V, json},
    sha2::{Digest, Sha256},
    std::path::Path,
};

// keep-sorted start
#[cfg(unix)]
mod clock;
#[cfg(unix)]
mod delivery;
#[cfg(unix)]
mod jobs;
#[cfg(unix)]
mod plugin_events;
#[cfg(unix)]
mod plugin_jobs;
#[cfg(unix)]
mod protocol;
#[cfg(unix)]
mod role;
#[cfg(unix)]
mod service;
#[cfg(unix)]
mod states;
#[cfg(unix)]
mod store;
#[cfg(all(test, unix))]
mod tests;
#[cfg(unix)]
mod tools;
#[cfg(unix)]
mod transport;
#[cfg(unix)]
mod wire;
// keep-sorted end

#[cfg(unix)]
use {
    role::{Channel, Role},
    states::{
        DeliveryState, JobState, Operation, PluginJobState, PluginRunState, ReviewStatus, RunState,
        Word,
    },
    store::Store,
};

#[cfg(unix)]
pub use {
    clock::{ttl as wake_seconds, upcoming},
    service::pid,
    transport::connect,
};

#[cfg(unix)]
fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

#[cfg(unix)]
fn digest(bytes: impl AsRef<[u8]>) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(unix)]
fn timestamp(t: i64) -> String {
    DateTime::from_timestamp(t, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[cfg(unix)]
fn text<'a>(v: &'a V, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

#[cfg(unix)]
fn number(v: &V, key: &str) -> i64 {
    v[key].as_i64().unwrap_or_default()
}

/// Run in a dedicated process, before the embedding app starts a GUI.
#[cfg(unix)]
pub fn run(args: Vec<String>) -> Result<()> {
    transport::run(args)
}
