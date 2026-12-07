//! Handling `provider:acp` replies (`start`, `finished`, `verified`) for
//! host-internal Tailor writer, suggester, and proposer runs.
//!
//! All SQLite persistence and `MemoryStore` updates run on
//! [`gpui::BackgroundExecutor`], never on the UI thread.

use {
    super::{
        TAILOR_PROPOSER, TAILOR_SUGGESTER, TAILOR_WRITER, now_ms,
        tailor::{data_str, persist_audit, persist_audit_and_sug},
    },
    crate::app::*,
    moonframe_activity::{
        Event, Via,
        memory::{MemoryStore, MemoryType, sanitize_memory_text},
        miners::format_date,
        tailor::{SuggestionStatus, parse_writer_output},
    },
    std::collections::BTreeMap,
};

impl Hub {
    /// Handles `provider:acp` replies. Returns `true` when the reply belonged
    /// to a host-internal Tailor run (so it is never delivered to Luau mods).
    pub(in crate::app) fn handle_tailor_acp_reply(&mut self, to: &str, msg: &Data) -> bool {
        let is_tailor = matches!(to, TAILOR_WRITER | TAILOR_SUGGESTER | TAILOR_PROPOSER);
        let Data::Map(fields) = msg else {
            return is_tailor;
        };
        let action = data_str(fields, "action").unwrap_or("");
        let run_id = data_str(fields, "run").map(str::to_owned);

        if to == moonframe_core::FEEDBACK && action == "finished" {
            if let Some(tailor) = &self.tailor {
                let status = data_str(fields, "status").unwrap_or("done");
                let mut ev = Event::new(&tailor.app_name, "feedback", Via::System, "acp:finished");
                ev.instance = run_id;
                ev.msg_fields = vec![status.to_owned()];
                tailor.log.record(ev);
            }
            return false;
        }
        if to == TAILOR_WRITER {
            self.finish_writer_reply(action, run_id, fields);
            return true;
        }
        if matches!(to, TAILOR_SUGGESTER | TAILOR_PROPOSER) {
            self.finish_proposer_reply(to, action, run_id, fields);
            return true;
        }
        false
    }

    fn finish_writer_reply(
        &mut self,
        action: &str,
        acp_run_id: Option<String>,
        fields: &BTreeMap<String, Data>,
    ) {
        let Some(tailor) = self.tailor.as_mut() else {
            return;
        };
        let Some(mut pending) = tailor.pending_writer.take() else {
            return;
        };
        let now = now_ms();
        let ok = matches!(fields.get("ok"), Some(Data::Bool(true)));
        if action == "start" {
            if !ok {
                let err = data_str(fields, "error").unwrap_or("failed to start writer");
                pending.audit.finished_at = Some(now);
                pending.audit.status = "failed".to_owned();
                pending.audit.summary = Some(err.chars().take(240).collect());
                persist_audit(&tailor.bg, &tailor.log, pending.audit);
                return;
            }
            if let Some(prompt) = data_str(fields, "prompt") {
                pending.audit.exact_input = prompt.to_owned();
            }
            pending.audit.acp_run_id = acp_run_id.clone();
            if pending.cancel_requested {
                pending.audit.finished_at = Some(now);
                pending.audit.status = "cancelled".to_owned();
                pending.audit.summary = Some("cancelled: consent revoked".to_owned());
                persist_audit(&tailor.bg, &tailor.log, pending.audit);
                if let Some(id) = acp_run_id {
                    self.send_tailor_cancel(TAILOR_WRITER, &id);
                }
                return;
            }
            pending.audit.status = "running".to_owned();
            persist_audit(&tailor.bg, &tailor.log, pending.audit.clone());
            tailor.pending_writer = Some(pending);
            return;
        }
        if action != "finished" {
            tailor.pending_writer = Some(pending);
            return;
        }
        if matches!(fields.get("model_mismatch"), Some(Data::Bool(true)))
            && let Some(actual) = data_str(fields, "actual_model")
            && !actual.is_empty()
        {
            tailor.active_model = actual.to_owned();
        }
        if pending.cancel_requested {
            pending.audit.finished_at = Some(now);
            pending.audit.status = "cancelled".to_owned();
            pending.audit.summary = Some("cancelled: consent revoked".to_owned());
            persist_audit(&tailor.bg, &tailor.log, pending.audit);
            return;
        }
        let message = data_str(fields, "message")
            .or_else(|| data_str(fields, "error"))
            .unwrap_or("")
            .to_owned();
        let actual_model = data_str(fields, "model").map(str::to_owned);
        let log = tailor.log.clone();
        let memory_dir = tailor.memory_dir.clone();
        let app_name = tailor.app_name.clone();
        let agent = tailor.active_agent.clone();
        let model = tailor.active_model.clone();
        let mut audit = pending.audit;
        let allowed_signals = pending.allowed_signals;
        audit.acp_run_id = acp_run_id.or(audit.acp_run_id);
        if let Some(m) = actual_model {
            audit.model = m;
        }
        audit.finished_at = Some(now);
        tailor
            .bg
            .spawn(async move {
                let today = format_date(now);
                let authorized = log.settings().agent_authorized(&agent, &model);
                let mut summary = String::new();
                if ok
                    && authorized
                    && let Some(output) = parse_writer_output(&message)
                {
                    let store = MemoryStore::new(memory_dir);
                    let mut written = 0usize;
                    for draft in output.upsert {
                        let Some(sig) = draft.signal_key.as_deref() else {
                            continue;
                        };
                        if !allowed_signals.contains(sig) {
                            continue;
                        }
                        if let Some(existing) = store.get(&draft.name)
                            && matches!(existing.kind, MemoryType::Rejected | MemoryType::Done)
                        {
                            continue;
                        }
                        if let Some(mut mem) = draft.into_memory(&app_name, &today) {
                            if mem.baseline_rate.is_none()
                                && let Some(existing) = store.get(&mem.name)
                            {
                                mem.baseline_rate = existing.baseline_rate;
                            }
                            if store.save(&mem).is_ok() {
                                written += 1;
                            }
                        }
                    }
                    let mut dropped = 0usize;
                    for name in output.drop {
                        if let Some(existing) = store.get(&name)
                            && existing.kind == MemoryType::Rejected
                        {
                            continue;
                        }
                        if matches!(store.remove(&name), Ok(true)) {
                            dropped += 1;
                        }
                    }
                    summary = format!("updated {written} memories, dropped {dropped}");
                    log.save_setting("last_writer_at", &now.to_string());
                } else if !authorized {
                    summary = "discarded: consent revoked".to_owned();
                } else if !message.is_empty() {
                    summary = message.chars().take(200).collect();
                }
                audit.status = if ok && authorized {
                    "done"
                } else {
                    "failed"
                }
                .to_owned();
                audit.summary = (!summary.is_empty()).then_some(summary);
                log.upsert_agent_run(audit);
            })
            .detach();
    }

    fn finish_proposer_reply(
        &mut self,
        sender: &str,
        action: &str,
        acp_run_id: Option<String>,
        fields: &BTreeMap<String, Data>,
    ) {
        let Some(tailor) = self.tailor.as_mut() else {
            return;
        };
        let now = now_ms();
        let ok = matches!(fields.get("ok"), Some(Data::Bool(true)));

        if action == "verified" {
            let Some(run_id) = acp_run_id else {
                return;
            };
            let Some((mut audit, mut sug)) = tailor.verifying_proposers.remove(&run_id) else {
                return;
            };
            let changed = matches!(fields.get("changed"), Some(Data::Bool(true)));
            let undone = matches!(fields.get("undone"), Some(Data::Bool(true)));
            let warning = data_str(fields, "warning").map(str::to_owned);
            let log = tailor.log.clone();
            let agent = tailor.active_agent.clone();
            let model = tailor.active_model.clone();
            if ok && changed && !undone {
                sug.status = SuggestionStatus::Applied;
                tailor
                    .bg
                    .spawn(async move {
                        if !log.settings().agent_authorized(&agent, &model) {
                            sug.status = SuggestionStatus::Dropped;
                            sug.outcome = Some("cancelled: consent revoked".to_owned());
                            audit.status = "cancelled".to_owned();
                        } else {
                            log.save_setting("last_proposer_at", &now.to_string());
                        }
                        log.upsert_agent_run(audit);
                        log.upsert_suggestion(sug);
                    })
                    .detach();
            } else {
                let reason = warning.unwrap_or_else(|| {
                    if undone {
                        "change failed app check and was undone".to_owned()
                    } else if !changed {
                        "agent made no file changes".to_owned()
                    } else {
                        "change failed verification".to_owned()
                    }
                });
                audit.status = "failed".to_owned();
                audit.summary = Some(reason.chars().take(240).collect());
                sug.status = SuggestionStatus::Dropped;
                sug.outcome = Some(reason.chars().take(240).collect());
                persist_audit_and_sug(&tailor.bg, &tailor.log, audit, sug);
            }
            return;
        }

        let Some(mut pending) = tailor.pending_proposer.take() else {
            return;
        };
        if pending.sender != sender {
            tailor.pending_proposer = Some(pending);
            return;
        }
        if action == "start" {
            if !ok {
                let err = data_str(fields, "error").unwrap_or("failed to start proposer");
                pending.audit.finished_at = Some(now);
                pending.audit.status = "failed".to_owned();
                pending.audit.summary = Some(err.chars().take(240).collect());
                if pending.was_pending {
                    pending.suggestion.status = SuggestionStatus::Pending;
                    pending.suggestion.outcome = Some(format!("apply failed: {err}"));
                } else {
                    pending.suggestion.status = SuggestionStatus::Dropped;
                    pending.suggestion.outcome = Some(format!("failed to start: {err}"));
                }
                persist_audit_and_sug(&tailor.bg, &tailor.log, pending.audit, pending.suggestion);
                return;
            }
            if let Some(prompt) = data_str(fields, "prompt") {
                pending.audit.exact_input = prompt.to_owned();
            }
            pending.audit.acp_run_id = acp_run_id.clone();
            if pending.is_edit {
                pending.suggestion.acp_run_id = acp_run_id.clone();
            }
            if pending.cancel_requested {
                pending.audit.finished_at = Some(now);
                pending.audit.status = "cancelled".to_owned();
                pending.audit.summary = Some("cancelled: consent revoked".to_owned());
                pending.suggestion.status = SuggestionStatus::Dropped;
                pending.suggestion.outcome = Some("cancelled: consent revoked".to_owned());
                persist_audit_and_sug(&tailor.bg, &tailor.log, pending.audit, pending.suggestion);
                if let Some(id) = acp_run_id {
                    self.send_tailor_cancel(sender, &id);
                }
                return;
            }
            pending.audit.status = "running".to_owned();
            persist_audit_and_sug(
                &tailor.bg,
                &tailor.log,
                pending.audit.clone(),
                pending.suggestion.clone(),
            );
            tailor.pending_proposer = Some(pending);
            return;
        }
        if action != "finished" {
            tailor.pending_proposer = Some(pending);
            return;
        }

        if matches!(fields.get("model_mismatch"), Some(Data::Bool(true)))
            && let Some(actual) = data_str(fields, "actual_model")
            && !actual.is_empty()
        {
            tailor.active_model = actual.to_owned();
        }
        let status = data_str(fields, "status").unwrap_or("failed");
        let message = data_str(fields, "message")
            .or_else(|| data_str(fields, "error"))
            .unwrap_or("");
        let succeeded = ok && status == "done" && !pending.cancel_requested;

        pending.audit.acp_run_id = acp_run_id.clone().or(pending.audit.acp_run_id);
        if let Some(m) = data_str(fields, "model") {
            pending.audit.model = m.to_owned();
        }
        pending.audit.finished_at = Some(now);
        pending.audit.status = if pending.cancel_requested {
            "cancelled"
        } else {
            status
        }
        .to_owned();
        pending.audit.summary = (!message.is_empty()).then(|| message.chars().take(240).collect());

        if !succeeded {
            if pending.was_pending && !pending.cancel_requested {
                pending.suggestion.status = SuggestionStatus::Pending;
                pending.suggestion.outcome = Some(format!("apply failed: {status}"));
            } else {
                pending.suggestion.status = SuggestionStatus::Dropped;
                pending.suggestion.outcome = Some(format!("dropped: {}", pending.audit.status));
            }
            persist_audit_and_sug(&tailor.bg, &tailor.log, pending.audit, pending.suggestion);
            return;
        }

        if !message.is_empty() {
            pending.suggestion.change_summary = sanitize_memory_text(message, 280);
        }

        if pending.is_edit {
            // Do NOT mark Applied yet: wait for ACP's post-edit `verified`
            // confirmation (which checks the app and undoes broken edits).
            let run_key = acp_run_id
                .or_else(|| pending.suggestion.acp_run_id.clone())
                .or_else(|| pending.audit.acp_run_id.clone());
            pending.suggestion.acp_run_id = run_key.clone();
            pending.suggestion.status = SuggestionStatus::Checking;
            persist_audit_and_sug(
                &tailor.bg,
                &tailor.log,
                pending.audit.clone(),
                pending.suggestion.clone(),
            );
            if let Some(key) = run_key {
                tailor
                    .verifying_proposers
                    .insert(key, (pending.audit, pending.suggestion));
            }
        } else {
            // Read-only proposal (`TAILOR_SUGGESTER`): zero files were touched.
            // Card becomes Pending with Apply / Never actions.
            pending.suggestion.acp_run_id = None;
            pending.suggestion.status = SuggestionStatus::Pending;
            let log = tailor.log.clone();
            let audit = pending.audit;
            let sug = pending.suggestion;
            tailor
                .bg
                .spawn(async move {
                    log.save_setting("last_proposer_at", &now.to_string());
                    log.upsert_agent_run(audit);
                    log.upsert_suggestion(sug);
                })
                .detach();
        }
    }
}
