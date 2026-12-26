//! What the devtools' Activity tab shows, as data for its mod.

use {
    super::{Outcome, Tailor},
    crate::app::Data,
    moonframe_activity::{
        ActivityLog, Event, Query, Via, format_day,
        memory::{Memory, MemoryStore},
        tailor::{AgentRunRecord, Suggestion, TailorSettings, example_sent_payload},
    },
    std::collections::BTreeMap,
};

fn map<const N: usize>(fields: [(&str, Data); N]) -> BTreeMap<String, Data> {
    fields
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

fn list<T>(items: Vec<T>, data: impl Fn(T) -> Data) -> Data {
    Data::List(items.into_iter().map(data).collect())
}

/// The log, memories and Tailor's settings now, with what `outcome` says.
pub(super) fn snapshot(
    log: &ActivityLog,
    tailor: &Tailor,
    filter_via: Option<Via>,
    outcome: &Outcome,
) -> BTreeMap<String, Data> {
    let events = log.recent(&Query {
        app: Some(log.app_name().to_owned()),
        via: filter_via,
        limit: 120,
        ..Query::default()
    });
    let stats = log.stats();
    let settings = log.settings();
    let memories = MemoryStore::new(tailor.memory_dir.clone()).list();
    let user_memories = MemoryStore::new(tailor.user_memory_dir.clone()).list();
    let suggestions = log.suggestions(30);
    let agent_runs = log.agent_runs(20);

    let mut fields = map([
        ("ok", Data::Bool(outcome.error.is_none())),
        ("app", Data::from(log.app_name())),
        ("writable", Data::Bool(log.writable())),
        ("active_agent", Data::from(tailor.agent.as_str())),
        ("active_model", Data::from(tailor.model.as_str())),
        (
            "example_input",
            Data::from(example_sent_payload(log.app_name())),
        ),
        ("events", list(events, event_data)),
        (
            "days",
            list(stats.days, |d| {
                Data::Map(map([
                    ("day", Data::Integer(d.day)),
                    ("label", Data::from(format_day(d.day))),
                    ("count", Data::Integer(d.count as i64)),
                ]))
            }),
        ),
        ("total_events", Data::Integer(stats.total_events as i64)),
        ("slow_events", Data::Integer(stats.slow_events as i64)),
        ("dropped_events", Data::Integer(stats.dropped_events as i64)),
        ("settings", settings_data(settings, tailor)),
        ("memories", list(memories, memory_data)),
        ("user_memories", list(user_memories, memory_data)),
        ("suggestions", list(suggestions, suggestion_data)),
        ("agent_runs", list(agent_runs, run_data)),
    ]);
    if let Some(ratio) = tailor.usage_ratio {
        fields.insert("usage_ratio".to_owned(), Data::Number(ratio));
    }
    if let Some(note) = &outcome.note {
        fields.insert("status".to_owned(), Data::from(note.as_str()));
    }
    if let Some(error) = &outcome.error {
        fields.insert("error".to_owned(), Data::from(error.as_str()));
    }
    fields
}

fn event_data(e: Event) -> Data {
    let mut m = map([
        ("id", Data::Integer(e.id)),
        ("time_ms", Data::Integer(e.time_ms)),
        ("module", Data::from(e.module)),
        ("via", Data::from(e.via.as_str())),
        ("msg", Data::from(e.msg_name)),
        ("count", Data::Integer(i64::from(e.count))),
    ]);
    if !e.msg_fields.is_empty() {
        m.insert("fields".to_owned(), Data::from(e.msg_fields.join(", ")));
    }
    if let Some(inst) = e.instance {
        m.insert("instance".to_owned(), Data::from(inst));
    }
    if let Some(shortcut) = e.shortcut {
        m.insert("shortcut".to_owned(), Data::from(shortcut));
    }
    if let Some(frame_ms) = e.frame_ms {
        m.insert("frame_ms".to_owned(), Data::Number(f64::from(frame_ms)));
    }
    Data::Map(m)
}

fn memory_data(m: Memory) -> Data {
    let mut map = map([
        ("name", Data::from(m.name)),
        ("description", Data::from(m.description)),
        ("type", Data::from(m.kind.as_str())),
        ("app", Data::from(m.app)),
        ("confidence", Data::Number(m.confidence)),
        ("seen", Data::Integer(m.evidence.seen as i64)),
        ("of", Data::Integer(m.evidence.of as i64)),
        ("since", Data::from(m.evidence.since)),
        ("body", Data::from(m.body)),
    ]);
    if let Some(suggest) = m.suggest {
        map.insert("suggest".to_owned(), Data::from(suggest));
    }
    if let Some(size) = m.size {
        map.insert("size".to_owned(), Data::from(size));
    }
    Data::Map(map)
}

fn suggestion_data(s: Suggestion) -> Data {
    let mut map = map([
        ("id", Data::from(s.id)),
        ("memory", Data::from(s.memory_name)),
        ("title", Data::from(s.title)),
        ("observed", Data::from(s.observed)),
        ("change", Data::from(s.change_summary)),
        ("size", Data::from(s.size.as_str())),
        ("status", Data::from(s.status.as_str())),
        ("created_at", Data::Integer(s.created_at)),
    ]);
    if let Some(run_id) = s.acp_run_id {
        map.insert("acp_run_id".to_owned(), Data::from(run_id));
    }
    if let Some(outcome) = s.outcome {
        map.insert("outcome".to_owned(), Data::from(outcome));
    }
    Data::Map(map)
}

fn run_data(r: AgentRunRecord) -> Data {
    let mut map = map([
        ("id", Data::from(r.id)),
        ("kind", Data::from(r.kind.as_str())),
        ("agent", Data::from(r.agent)),
        ("model", Data::from(r.model)),
        ("started_at", Data::Integer(r.started_at)),
        ("status", Data::from(r.status)),
        ("exact_input", Data::from(r.exact_input)),
    ]);
    if let Some(summary) = r.summary {
        map.insert("summary".to_owned(), Data::from(summary));
    }
    Data::Map(map)
}

fn settings_data(settings: TailorSettings, tailor: &Tailor) -> Data {
    let Tailor { agent, model, .. } = tailor;
    let mut settings_map = map([
        ("logging_enabled", Data::Bool(settings.logging_enabled)),
        ("logging_needs_ask", Data::Bool(settings.logging_needs_ask)),
        ("logging_paused", Data::Bool(settings.logging_paused)),
        ("level", Data::from(settings.level.as_str())),
        (
            "agent_authorized",
            Data::Bool(settings.agent_authorized(agent, model)),
        ),
        (
            "consent_stale",
            Data::Bool(settings.consent_stale(agent, model)),
        ),
    ]);
    if let Some(consent) = settings.consent {
        settings_map.insert("consent_agent".to_owned(), Data::from(consent.agent));
        settings_map.insert("consent_model".to_owned(), Data::from(consent.model));
    }
    Data::Map(settings_map)
}
