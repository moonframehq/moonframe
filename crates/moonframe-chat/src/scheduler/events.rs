//! Streams of events plugins publish, as sources a schedule can watch. The
//! service gets the names of all of them, and the newest event of those an
//! active schedule or open review watches. What is in an event is the
//! plugin's, so it only ever reaches an agent as result data.
use super::*;

#[cfg(feature = "events")]
#[path = "events/streams.rs"]
mod streams;
#[cfg(all(test, feature = "events"))]
#[path = "events/tests.rs"]
mod tests;

#[cfg(feature = "events")]
pub(super) use streams::Streams;
#[cfg(all(test, feature = "events"))]
pub(super) use tests::weather;

/// A build without the `events` provider has no streams.
#[cfg(not(feature = "events"))]
pub(super) struct Streams;

#[cfg(not(feature = "events"))]
impl Streams {
    pub(super) fn start(_home: &Home) -> Self {
        Self
    }

    pub(super) fn sync(&self) -> Result<()> {
        Ok(())
    }
}

/// How many events came since the last check, if `result` is an event's. The
/// service counts them; nothing here is the plugin's word.
fn came(result: &V) -> Option<i64> {
    result["event"].as_object()?;
    result["new_events"].as_i64()
}

/// What a woken chat is told before the data: only the newest of several is
/// in it.
pub(super) fn several(result: &V) -> String {
    match came(result) {
        Some(count) if count > 1 => format!(
            "{count} events came since the last check. They count as one change, and only the newest is below.\n\n"
        ),
        _ => String::new(),
    }
}

/// How the inbox shows a result.
pub(super) fn inbox_text(result: &V) -> String {
    let event = &result["event"];
    if let Some(count) = came(result)
        && let Some(stream) = event["stream"].as_str()
    {
        let new = if count == 1 {
            "1 new event".to_owned()
        } else {
            format!("{count} new events, the last one")
        };
        return format!("{new} in {stream}: {}", event["data"]);
    }
    result["message"]
        .as_str()
        .or(result["error"].as_str())
        .map_or_else(|| result.to_string(), str::to_owned)
}
