//! Tailor: local interaction log, idle miners, memory files, and improvement
//! lifecycle for Moonframe apps.
//!
//! Privacy by construction:
//! - Events store action names and top-level field *names*, never field values,
//!   typed characters, prompt text, terminal output, or file contents.
//! - Everything stays local in `activity.sqlite` (30-day raw retention;
//!   durable aggregates kept longer). Nothing goes to an agent without explicit
//!   per-app consent naming the agent and model ([`tailor::AgentConsent`]).
//!
//! Hot-path performance:
//! - [`ActivityLog::record`] checks two relaxed atomics and pushes onto a
//!   bounded `sync_channel` with non-blocking `try_send` — never doing I/O or
//!   waiting on a lock on the main thread. If the channel is ever full, the
//!   event is dropped and counted.

// keep-sorted start
mod counts;
pub mod memory;
pub mod miners;
mod reader;
mod schema;
pub mod tailor;
mod writer;
// keep-sorted end

#[cfg(test)]
mod tests;

use {
    crate::{
        memory::MemoryStore,
        miners::{AggregateRecord, MinedReport},
        reader::Readers,
        tailor::{AgentConsent, AgentRunRecord, Suggestion, TailorLevel, TailorSettings},
        writer::{DAY_MS, DROP_SHUTDOWN_TIMEOUT, Write, Writer, now_ms},
    },
    moonframe_core::Data,
    rusqlite::{Connection, OpenFlags},
    serde::{Deserialize, Serialize},
    std::{
        path::{Path, PathBuf},
        sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering},
    },
};
pub use {
    counts::{ActionCount, most_used},
    schema::MIGRATIONS,
};

/// Raw events older than this are pruned automatically.
pub const RETENTION_DAYS: i64 = 30;
/// Maximum length of a recorded message name.
const MAX_NAME_LEN: usize = 64;
/// Maximum number of top-level field names recorded per message.
const MAX_FIELDS: usize = 16;

static NEXT_MEMORY_DB: AtomicUsize = AtomicUsize::new(1);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error("cannot create {path}: {source}")]
    Folder {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("activity migration {step} failed: {source}")]
    Migration {
        step: usize,
        source: rusqlite::Error,
    },
    #[error("cannot open the activity database {path}: {source}")]
    Open {
        path: PathBuf,
        source: rusqlite::Error,
    },
    #[error("cannot start the activity writer: {0}")]
    Thread(std::io::Error),
    #[error(transparent)]
    Wal(moonkit_sqlite::Error),
    // keep-sorted end
}

/// How an interaction reached the app (section 1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    // keep-sorted start
    Click,
    Drag,
    Key,
    Menu,
    Palette,
    Scroll,
    System,
    Type,
    Window,
    // keep-sorted end
}

impl Via {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Drag => "drag",
            Self::Key => "key",
            Self::Menu => "menu",
            Self::Palette => "palette",
            Self::Scroll => "scroll",
            Self::System => "system",
            Self::Type => "type",
            Self::Window => "window",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "click" => Some(Self::Click),
            "drag" => Some(Self::Drag),
            "key" => Some(Self::Key),
            "menu" => Some(Self::Menu),
            "palette" => Some(Self::Palette),
            "scroll" => Some(Self::Scroll),
            "system" => Some(Self::System),
            "type" => Some(Self::Type),
            "window" => Some(Self::Window),
            _ => None,
        }
    }
}

/// One recorded interaction event. Structurally cannot carry field values,
/// typed text, or prompt text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: i64,
    pub time_ms: i64,
    pub app: String,
    pub module: String,
    pub instance: Option<String>,
    pub view_path: Option<String>,
    pub via: Via,
    pub msg_name: String,
    pub msg_fields: Vec<String>,
    pub shortcut: Option<String>,
    pub dur_ms: Option<u32>,
    pub frame_ms: Option<f32>,
    pub count: u32,
}

impl Event {
    /// Creates a new event stamped with `now_ms()`.
    pub fn new(
        app: impl Into<String>,
        module: impl Into<String>,
        via: Via,
        msg_name: impl Into<String>,
    ) -> Self {
        Self {
            id: 0,
            time_ms: now_ms(),
            app: app.into(),
            module: sanitize_name(&module.into()),
            instance: None,
            view_path: None,
            via,
            msg_name: sanitize_name(&msg_name.into()),
            msg_fields: Vec::new(),
            shortcut: None,
            dur_ms: None,
            frame_ms: None,
            count: 1,
        }
    }

    /// Creates an event from a Luau message [`Data`], extracting ONLY its
    /// semantic name and top-level field names — never any field values.
    pub fn from_message(
        app: impl Into<String>,
        module: impl Into<String>,
        via: Via,
        msg: &Data,
    ) -> Self {
        let (msg_name, msg_fields) = extract_msg_shape(msg);
        Self {
            id: 0,
            time_ms: now_ms(),
            app: app.into(),
            module: sanitize_name(&module.into()),
            instance: None,
            view_path: None,
            via,
            msg_name,
            msg_fields,
            shortcut: None,
            dur_ms: None,
            frame_ms: None,
            count: 1,
        }
    }
}

/// Query filters for inspecting the raw activity log in devtools.
#[derive(Clone, Debug, Default)]
pub struct Query {
    pub app: Option<String>,
    pub via: Option<Via>,
    pub module: Option<String>,
    pub day: Option<i64>,
    pub limit: usize,
}

/// Number of raw events recorded on one UTC epoch day (`time_ms / 86_400_000`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayCount {
    pub day: i64,
    pub count: u64,
}

/// Aggregate statistics shown in the devtools Activity header.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityStats {
    pub total_events: u64,
    pub slow_events: u64,
    pub dropped_events: u64,
    pub days: Vec<DayCount>,
}

/// Handle to an app profile's local activity log (`activity.sqlite`).
pub struct ActivityLog {
    app: String,
    from_cask: bool,
    readers: Readers,
    writer: Option<Writer>,
    enabled: AtomicBool,
    paused: AtomicBool,
    last_event_ms: AtomicI64,
}

impl ActivityLog {
    /// Opens or creates `activity.sqlite` at `path` for `app`.
    ///
    /// Apps installed from a cask start with logging off until the user opts in
    /// (section 1.3); the user's own apps start with logging enabled.
    pub fn open(path: &Path, app: impl Into<String>, from_cask: bool) -> Result<Self, Error> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|source| Error::Folder {
                path: folder.to_owned(),
                source,
            })?;
        }
        let writer_flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut connection =
            Connection::open_with_flags(path, writer_flags).map_err(|source| Error::Open {
                path: path.to_owned(),
                source,
            })?;
        let newer = schema::prepare(&mut connection, true)?;
        if newer {
            tracing::warn!(
                "{} was written by a newer app; reading activity without saving",
                path.display()
            );
            drop(connection);
            let readers = Readers::open_disk(path)?;
            let settings = TailorSettings::from_map(&readers.settings(), from_cask);
            return Ok(Self {
                app: app.into(),
                from_cask,
                readers,
                writer: None,
                enabled: AtomicBool::new(settings.logging_enabled),
                paused: AtomicBool::new(settings.logging_paused),
                last_event_ms: AtomicI64::new(0),
            });
        }
        let readers = Readers::open_disk(path)?;
        let settings = TailorSettings::from_map(&readers.settings(), from_cask);
        let writer = Writer::start(connection)?;
        Ok(Self {
            app: app.into(),
            from_cask,
            readers,
            writer: Some(writer),
            enabled: AtomicBool::new(settings.logging_enabled),
            paused: AtomicBool::new(settings.logging_paused),
            last_event_ms: AtomicI64::new(0),
        })
    }

    /// Shared-cache in-memory activity database for unit tests and benchmarks.
    pub fn in_memory(app: impl Into<String>, from_cask: bool) -> Result<Self, Error> {
        let name = format!(
            "file:moonframe-activity-{}?mode=memory&cache=shared",
            NEXT_MEMORY_DB.fetch_add(1, Ordering::Relaxed)
        );
        let writer_flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut connection =
            Connection::open_with_flags(&name, writer_flags).map_err(|source| Error::Open {
                path: PathBuf::from(&name),
                source,
            })?;
        schema::prepare(&mut connection, false)?;
        let readers = Readers::open_memory(&name)?;
        let writer = Writer::start(connection)?;
        let settings = TailorSettings::default_for_app(from_cask);
        Ok(Self {
            app: app.into(),
            from_cask,
            readers,
            writer: Some(writer),
            enabled: AtomicBool::new(settings.logging_enabled),
            paused: AtomicBool::new(settings.logging_paused),
            last_event_ms: AtomicI64::new(0),
        })
    }

    pub fn app_name(&self) -> &str {
        &self.app
    }

    pub fn writable(&self) -> bool {
        self.writer.is_some()
    }

    #[inline]
    pub fn is_recording(&self) -> bool {
        self.enabled.load(Ordering::Relaxed) && !self.paused.load(Ordering::Relaxed)
    }

    /// Hot-path event recording. Strictly non-blocking: checks two atomics and
    /// calls `try_send` on the bounded channel, dropping if full.
    #[inline]
    pub fn record(&self, mut event: Event) -> bool {
        if !self.is_recording() {
            return false;
        }
        let Some(writer) = &self.writer else {
            return false;
        };
        sanitize_in_place(&mut event.module);
        if let Some(instance) = event.instance.as_mut() {
            sanitize_in_place(instance);
        }
        if let Some(view_path) = event.view_path.as_mut() {
            sanitize_in_place(view_path);
        }
        sanitize_in_place(&mut event.msg_name);
        for field in &mut event.msg_fields {
            sanitize_in_place(field);
        }
        let prev = self.last_event_ms.swap(event.time_ms, Ordering::Relaxed);
        if event.dur_ms.is_none() && prev > 0 && event.time_ms >= prev {
            let delta = event.time_ms.saturating_sub(prev);
            event.dur_ms = Some(u32::try_from(delta.min(i64::from(u32::MAX))).unwrap_or(u32::MAX));
        }
        writer.try_record(event)
    }

    /// Enables or disables local logging for this app and persists the choice.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        self.save_setting(
            "logging_enabled",
            if enabled {
                "true"
            } else {
                "false"
            },
        );
    }

    /// Pauses or resumes local logging and persists the toggle.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
        self.save_setting(
            "logging_paused",
            if paused {
                "true"
            } else {
                "false"
            },
        );
    }

    /// Deletes all raw events from UTC epoch day `day` (`time_ms / 86_400_000`).
    pub fn forget_day(&self, day: i64) {
        if let Some(writer) = &self.writer {
            writer.send_control(Write::ForgetDay(day));
        }
    }

    /// Deletes all raw events for today (UTC).
    pub fn forget_today(&self) {
        self.forget_day(now_ms().div_euclid(DAY_MS));
    }

    /// Deletes all raw events.
    pub fn forget_all(&self) {
        if let Some(writer) = &self.writer {
            writer.send_control(Write::ForgetAll);
        }
    }

    /// Prunes raw events older than `retention_days` days.
    pub fn prune_retention(&self, retention_days: i64) {
        if let Some(writer) = &self.writer {
            writer.send_control(Write::PruneBefore(writer::cutoff_ms(retention_days)));
        }
    }

    pub fn recent(&self, query: &Query) -> Vec<Event> {
        self.readers.recent_events(query)
    }

    pub fn stats(&self) -> ActivityStats {
        let mut stats = self.readers.stats(Some(&self.app));
        stats.dropped_events = self.writer.as_ref().map_or(0, Writer::dropped);
        stats
    }

    pub fn settings(&self) -> TailorSettings {
        TailorSettings::from_map(&self.readers.settings(), self.from_cask)
    }

    pub fn save_setting(&self, key: &str, value: &str) {
        if let Some(writer) = &self.writer {
            writer.send_control(Write::SaveSetting(key.to_owned(), value.to_owned()));
        }
    }

    /// Grants explicit agent consent (section 1.5) and optionally sets level
    /// (defaulting from `Off` to `Suggest` as specified in 3.1).
    pub fn grant_agent_consent(&self, agent: &str, model: &str, level: TailorLevel) {
        let consent = AgentConsent {
            agent: agent.to_owned(),
            model: model.to_owned(),
            granted_at: now_ms(),
        };
        if let Ok(json) = serde_json::to_string(&consent) {
            self.save_setting("agent_consent", &json);
        }
        let target = if level == TailorLevel::Off {
            TailorLevel::Suggest
        } else {
            level
        };
        self.save_setting("level", target.as_str());
    }

    /// Revokes agent consent and turns background agent runs off immediately
    /// (section 1.5: "Turning it off stops runs at once; the log and the miners
    /// carry on, and their memories stay local").
    pub fn revoke_agent_consent(&self) {
        self.save_setting("agent_consent", "");
        self.save_setting("level", TailorLevel::Off.as_str());
    }

    /// Sets the Tailor level (`off`, `suggest`, `apply_small`). Refuses to move
    /// off `Off` when valid consent has not been granted.
    pub fn set_level(&self, level: TailorLevel, active_agent: &str, active_model: &str) -> bool {
        if level != TailorLevel::Off {
            let current = self.settings();
            if !current
                .consent
                .as_ref()
                .is_some_and(|c| c.matches(active_agent, active_model))
            {
                return false;
            }
        }
        self.save_setting("level", level.as_str());
        true
    }

    pub fn save_aggregates(&self, records: Vec<AggregateRecord>) {
        if let Some(writer) = &self.writer
            && !records.is_empty()
        {
            writer.send_control(Write::SaveAggregates(records));
        }
    }

    pub fn aggregates(&self) -> Vec<AggregateRecord> {
        self.readers.aggregates(&self.app)
    }

    pub fn upsert_agent_run(&self, run: AgentRunRecord) {
        if let Some(writer) = &self.writer {
            writer.send_control(Write::UpsertAgentRun(run));
        }
    }

    pub fn agent_runs(&self, limit: usize) -> Vec<AgentRunRecord> {
        self.readers.agent_runs(limit)
    }

    pub fn upsert_suggestion(&self, suggestion: Suggestion) {
        if let Some(writer) = &self.writer {
            writer.send_control(Write::UpsertSuggestion(suggestion));
        }
    }

    pub fn suggestions(&self, limit: usize) -> Vec<Suggestion> {
        self.readers.suggestions(Some(&self.app), limit)
    }

    /// Runs the deterministic miners over the last 30 days of events, persists
    /// durable aggregates, syncs `memory_store` files, and evaluates any
    /// suggestions due for 14-day outcome measurement.
    pub fn run_miners(&self, memory_store: &MemoryStore) -> MinedReport {
        let now = now_ms();
        let since = now.saturating_sub(miners::MINE_WINDOW_MS);
        let events = self.readers.events_since(&self.app, since, 50_000);
        let report = miners::mine(&events, &self.app, now);
        self.save_aggregates(report.aggregates.clone());
        if let Err(error) = memory_store.sync_findings(&report.findings, &self.app) {
            tracing::warn!("could not sync tailor memories: {error}");
        }
        self.save_setting("last_mined_at", &now.to_string());
        self.evaluate_due_outcomes(&events, memory_store, now);
        report
    }

    /// Checks kept/applied suggestions older than 14 days and measures whether
    /// their target signal improved (section 3.3).
    fn evaluate_due_outcomes(&self, events: &[Event], memory_store: &MemoryStore, now: i64) {
        let due_ms = tailor::MEASURE_AFTER_DAYS * DAY_MS;
        let today = miners::format_date(now);
        for mut suggestion in self.suggestions(50) {
            if !matches!(
                suggestion.status,
                tailor::SuggestionStatus::Kept | tailor::SuggestionStatus::Applied
            ) {
                continue;
            }
            let Some(since) = suggestion.applied_at else {
                continue;
            };
            if suggestion.measured_at.is_some() || now.saturating_sub(since) < due_ms {
                continue;
            }
            let Some(measured) = miners::measure_signal(events, &suggestion.signal_key, since)
            else {
                continue;
            };
            suggestion.measured_at = Some(now);
            if tailor::outcome_improved(suggestion.baseline_rate, measured) {
                let note = format!(
                    "improved: {:.2} -> {:.2}",
                    suggestion.baseline_rate, measured
                );
                suggestion.outcome = Some(note.clone());
                let _ = memory_store.mark_done(&suggestion.memory_name, &note);
            } else {
                let note = format!(
                    "no improvement: {:.2} -> {:.2}",
                    suggestion.baseline_rate, measured
                );
                suggestion.outcome = Some(note.clone());
                suggestion.status = tailor::SuggestionStatus::OfferUndo;
                let _ =
                    memory_store.mark_rejected(&suggestion.memory_name, &self.app, &note, &today);
            }
            self.upsert_suggestion(suggestion);
        }
    }

    pub fn flush(&self) {
        if let Some(writer) = &self.writer {
            writer.flush();
        }
    }

    pub fn dropped(&self) -> u64 {
        self.writer.as_ref().map_or(0, Writer::dropped)
    }

    /// Reads one raw setting key (mostly for tests).
    pub fn raw_setting(&self, key: &str) -> Option<String> {
        self.readers.setting(key)
    }
}

impl Drop for ActivityLog {
    fn drop(&mut self) {
        self.readers.clear_idle();
        if let Some(writer) = &mut self.writer {
            writer.shutdown(DROP_SHUTDOWN_TIMEOUT);
        }
    }
}

/// Extracts ONLY the semantic message name and sorted top-level field *names*
/// from a Luau [`Data`] payload — never any field values or free-form content.
pub fn extract_msg_shape(msg: &Data) -> (String, Vec<String>) {
    match msg {
        Data::String(text) => (sanitize_name(text), Vec::new()),
        Data::Map(fields) => {
            let mut names: Vec<String> = fields
                .keys()
                .take(MAX_FIELDS)
                .map(|k| sanitize_name(k))
                .collect();
            names.sort();
            let msg_name = match fields.get("msg") {
                Some(Data::String(name)) => sanitize_name(name),
                _ => names.first().cloned().unwrap_or_else(|| "map".to_owned()),
            };
            (msg_name, names)
        },
        Data::Nil => ("nil".to_owned(), Vec::new()),
        Data::Bool(_) => ("bool".to_owned(), Vec::new()),
        Data::Integer(_) | Data::Number(_) => ("number".to_owned(), Vec::new()),
        Data::List(_) | Data::VirtualList(_) => ("list".to_owned(), Vec::new()),
    }
}

/// Returns `true` when any identifier segment looks like a secret/API token
/// (16+ chars mixing digits and letters, such as hex hashes or base64 keys).
pub(crate) fn looks_like_token(s: &str) -> bool {
    s.split(['-', '_', ':', '/', '.', '#']).any(|seg| {
        seg.len() >= 16
            && seg.bytes().any(|b| b.is_ascii_digit())
            && seg.bytes().any(|b| b.is_ascii_alphabetic())
    })
}

/// Returns `true` when `s` is already a short identifier token with no
/// whitespace, control characters, URLs, quotes, markup, or secret-like tokens.
fn is_clean_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_NAME_LEN
        && !s.starts_with('#')
        && !s.contains("://")
        && !looks_like_token(s)
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.' | b'/' | b'#')
        })
}

/// Sanitizes an action, module, instance, or field name: rejects whitespace
/// (including single-space command fragments), control characters, markup,
/// and strings over `MAX_NAME_LEN`, replacing them with `<text>`.
pub fn sanitize_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "empty".to_owned();
    }
    if !is_clean_name(trimmed) {
        return "<text>".to_owned();
    }
    trimmed.to_owned()
}

fn sanitize_in_place(field: &mut String) {
    if field == "<text>" || is_clean_name(field) {
        return;
    }
    *field = sanitize_name(field);
}

/// Formats a UTC epoch day (`time_ms / 86_400_000`) as `YYYY-MM-DD`.
pub fn format_day(day: i64) -> String {
    miners::format_date(day.saturating_mul(DAY_MS))
}
