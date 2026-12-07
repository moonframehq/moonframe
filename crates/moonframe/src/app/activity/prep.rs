//! Background preparation helpers for Tailor: building writer/suggester/proposer
//! payloads off the main thread, cross-app memory promotion, and reading plan
//! usage headroom from `app.usage`.

use {
    super::now_ms,
    moonframe_activity::{
        ActivityLog,
        memory::{Memory, MemoryStore, MemoryType, mine_cross_app},
        miners::{MinedReport, format_date},
        tailor::{
            GuardrailCheck, MAX_USAGE_RATIO, Suggestion, SuggestionSize, SuggestionStatus,
            TailorLevel, TailorSettings, build_proposer_prompt, build_suggester_prompt,
            build_writer_prompt, can_run_proposer, pick_candidate,
        },
    },
    moonframe_core::Data,
    std::{
        collections::{BTreeMap, BTreeSet},
        path::Path,
    },
};

/// Writer run payload prepared off the main thread.
pub(super) struct PreparedWriter {
    pub(super) consent_epoch: u64,
    pub(super) instructions: String,
    pub(super) context_json: String,
    pub(super) allowed_signals: BTreeSet<String>,
    pub(super) settings: TailorSettings,
}

/// Suggester/proposer run payload prepared off the main thread.
pub(super) struct PreparedProposer {
    pub(super) consent_epoch: u64,
    pub(super) is_edit: bool,
    pub(super) existing_suggestion: Option<Suggestion>,
    pub(super) candidate: Memory,
    pub(super) instructions: String,
    pub(super) context_json: String,
    pub(super) settings: TailorSettings,
}

/// Prepares a Tailor writer prompt and allow-listed signal keys off the main thread.
pub(super) fn prepare_writer_on_bg(
    log: &ActivityLog,
    memory_dir: &Path,
    report: &MinedReport,
    consent_epoch: u64,
) -> PreparedWriter {
    let settings = log.settings();
    let store = MemoryStore::new(memory_dir.to_owned());
    let memories = store.list();
    let rejected_signals: BTreeSet<String> = memories
        .iter()
        .filter(|m| m.kind == MemoryType::Rejected)
        .filter_map(|m| m.signal_key.clone())
        .collect();
    let mut allowed_signals: BTreeSet<String> = report
        .findings
        .iter()
        .map(|f| f.signal_key.clone())
        .filter(|sig| !rejected_signals.contains(sig))
        .collect();
    for mem in &memories {
        if mem.kind != MemoryType::Rejected
            && let Some(sig) = &mem.signal_key
            && !rejected_signals.contains(sig)
        {
            allowed_signals.insert(sig.clone());
        }
    }
    let guide = moonframe_providers::editable().and_then(|e| e.guide.as_deref());
    let (instructions, context_json) = build_writer_prompt(report, &memories, guide);
    PreparedWriter {
        consent_epoch,
        instructions,
        context_json,
        allowed_signals,
        settings,
    }
}

/// Prepares a Tailor suggester (read-only) or proposer (edit) run off the main thread.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_proposer_on_bg(
    log: &ActivityLog,
    memory_dir: &Path,
    manual: bool,
    apply_suggestion_id: Option<&str>,
    active_agent: &str,
    active_model: &str,
    usage_ratio: Option<f64>,
    consent_epoch: u64,
    now: i64,
) -> Result<PreparedProposer, String> {
    let settings = log.settings();
    let store = MemoryStore::new(memory_dir.to_owned());
    let memories = store.list();
    let suggestions = log.suggestions(50);

    let (existing_suggestion, candidate, is_edit) = if let Some(sug_id) = apply_suggestion_id {
        if !settings.agent_authorized(active_agent, active_model) {
            return Err("grant agent consent for the current agent and model first".to_owned());
        }
        if let Some(ratio) = usage_ratio
            && ratio >= MAX_USAGE_RATIO
        {
            return Err("stopped: plan usage limit is near".to_owned());
        }
        let existing = suggestions
            .into_iter()
            .find(|s| {
                s.id == sug_id && s.status == SuggestionStatus::Pending && s.acp_run_id.is_none()
            })
            .ok_or_else(|| "suggestion is not pending application".to_owned())?;
        let rejected_signals: BTreeSet<&str> = memories
            .iter()
            .filter(|m| m.kind == MemoryType::Rejected)
            .filter_map(|m| m.signal_key.as_deref())
            .collect();
        let candidate = memories
            .iter()
            .find(|m| {
                m.name == existing.memory_name
                    && !matches!(m.kind, MemoryType::Rejected | MemoryType::Done)
                    && m.signal_key
                        .as_deref()
                        .is_none_or(|sig| !rejected_signals.contains(sig))
            })
            .cloned()
            .ok_or_else(|| "backing memory is missing or rejected".to_owned())?;
        (Some(existing), candidate, true)
    } else {
        let candidate = pick_candidate(&memories, &suggestions)
            .cloned()
            .ok_or_else(|| "no eligible high-confidence memory to propose".to_owned())?;
        if manual {
            if !settings.agent_authorized(active_agent, active_model) {
                return Err("grant agent consent for the current agent and model first".to_owned());
            }
            if let Some(ratio) = usage_ratio
                && ratio >= MAX_USAGE_RATIO
            {
                return Err("stopped: plan usage limit is near".to_owned());
            }
        } else if let GuardrailCheck::Blocked(reason) = can_run_proposer(
            &settings,
            active_agent,
            active_model,
            usage_ratio,
            Some(&candidate),
            now,
        ) {
            return Err(reason.to_owned());
        }
        let size = candidate
            .size
            .as_deref()
            .and_then(SuggestionSize::parse)
            .unwrap_or(SuggestionSize::Small);
        let is_edit = settings.level == TailorLevel::ApplySmall && size == SuggestionSize::Small;
        (None, candidate, is_edit)
    };

    let rejected: Vec<Memory> = memories
        .into_iter()
        .filter(|m| m.kind == MemoryType::Rejected)
        .collect();
    let approved_proposal = existing_suggestion
        .as_ref()
        .map(|s| s.change_summary.as_str());
    let (instructions, context_json) = if is_edit {
        build_proposer_prompt(&candidate, &rejected, approved_proposal)
    } else {
        build_suggester_prompt(&candidate, &rejected)
    };

    Ok(PreparedProposer {
        consent_epoch,
        is_edit,
        existing_suggestion,
        candidate,
        instructions,
        context_json,
        settings,
    })
}

pub(super) fn run_cross_app_mining(memory_dir: &Path, user_memory_dir: &Path) {
    let Some(parent) = memory_dir.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    let stores: Vec<MemoryStore> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .map(MemoryStore::new)
        .collect();
    if stores.len() < 2 {
        return;
    }
    let today = format_date(now_ms());
    let user_store = MemoryStore::new(user_memory_dir.to_owned());
    let _ = mine_cross_app(&stores, &user_store, &today);
}

pub(super) fn extract_usage_ratio(data: &Data) -> Option<f64> {
    let Data::Map(fields) = data else {
        return None;
    };
    let Data::List(providers) = fields.get("providers")? else {
        return None;
    };
    let mut max_ratio: Option<f64> = None;
    let mut record = |val: f64| {
        let ratio = if val > 1.0 {
            val / 100.0
        } else {
            val
        };
        let clamped = ratio.clamp(0.0, 1.0);
        max_ratio = Some(max_ratio.map_or(clamped, |m| m.max(clamped)));
    };
    for provider in providers {
        let Data::Map(item) = provider else {
            continue;
        };
        // `moonframe-usage` publishes the tightest fraction under `used` (0..=1).
        for key in ["used", "percent", "used_percent", "ratio"] {
            if let Some(v) = data_f64(item, key) {
                record(v);
            }
        }
        if let Some(Data::List(windows)) = item.get("windows") {
            for win in windows {
                if let Data::Map(w) = win
                    && let Some(v) = data_f64(w, "used")
                {
                    record(v);
                }
            }
        }
    }
    max_ratio
}

fn data_f64(fields: &BTreeMap<String, Data>, key: &str) -> Option<f64> {
    match fields.get(key) {
        Some(Data::Number(n)) if n.is_finite() => Some(*n),
        Some(Data::Integer(n)) => Some(*n as f64),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use {super::extract_usage_ratio, moonframe_core::Data, std::collections::BTreeMap};

    #[test]
    fn extract_usage_ratio_reads_moonframe_usage_used_field() {
        let data = Data::Map(BTreeMap::from([(
            "providers".to_owned(),
            Data::List(vec![Data::Map(BTreeMap::from([
                ("id".to_owned(), Data::from("claude")),
                ("used".to_owned(), Data::Number(0.88)),
                (
                    "windows".to_owned(),
                    Data::List(vec![Data::Map(BTreeMap::from([(
                        "used".to_owned(),
                        Data::Number(0.92),
                    )]))]),
                ),
            ]))]),
        )]));
        assert_eq!(extract_usage_ratio(&data), Some(0.92));
    }
}
