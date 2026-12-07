//! Handling `provider:acp` replies (`start`, `finished`, `verified`) for
//! host-internal Tailor writer, suggester, and proposer runs.
//!
//! Every SQLite write and `MemoryStore` update is pushed onto
//! `tailor.persist` (a single FIFO background worker) so earlier states can
//! never overwrite later completed states and the UI thread never blocks.

use {
    super::{
        TAILOR_PROPOSER, TAILOR_SUGGESTER, TAILOR_WRITER, now_ms,
        persist::PersistOp,
        tailor::{VerifyingProposer, data_str, restore_pending_after_failure},
    },
    crate::app::*,
    moonframe_activity::{Event, Via, memory::sanitize_memory_text, tailor::SuggestionStatus},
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
                tailor.persist.audit(pending.audit);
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
                tailor.persist.audit(pending.audit);
                if let Some(id) = acp_run_id {
                    self.send_tailor_cancel(TAILOR_WRITER, &id);
                }
                return;
            }
            pending.audit.status = "running".to_owned();
            tailor.persist.audit(pending.audit.clone());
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
            && tailor.active_model != actual
        {
            tailor.active_model = actual.to_owned();
            tailor.bump_consent_epoch();
        }
        if pending.cancel_requested {
            pending.audit.finished_at = Some(now);
            pending.audit.status = "cancelled".to_owned();
            pending.audit.summary = Some("cancelled: consent revoked".to_owned());
            tailor.persist.audit(pending.audit);
            return;
        }
        let message = data_str(fields, "message")
            .or_else(|| data_str(fields, "error"))
            .unwrap_or("")
            .to_owned();
        let mut audit = pending.audit;
        audit.acp_run_id = acp_run_id.or(audit.acp_run_id);
        if let Some(m) = data_str(fields, "model") {
            audit.model = m.to_owned();
        }
        audit.finished_at = Some(now);
        tailor.persist.send(PersistOp::FinishWriter {
            memory_dir: tailor.memory_dir.clone(),
            app_name: tailor.app_name.clone(),
            agent: tailor.active_agent.clone(),
            model: tailor.active_model.clone(),
            ok,
            message,
            now,
            allowed_signals: pending.allowed_signals,
            audit,
        });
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
            let Some(mut verifying) = tailor.verifying_proposers.remove(&run_id) else {
                return;
            };
            let changed = matches!(fields.get("changed"), Some(Data::Bool(true)));
            let undone = matches!(fields.get("undone"), Some(Data::Bool(true)));
            let warning = data_str(fields, "warning").map(str::to_owned);
            if ok && changed && !undone {
                verifying.suggestion.status = SuggestionStatus::Applied;
                verifying.suggestion.applied_at = Some(now);
                tailor.persist.send(PersistOp::VerifyProposer {
                    agent: tailor.active_agent.clone(),
                    model: tailor.active_model.clone(),
                    now,
                    audit: verifying.audit,
                    suggestion: verifying.suggestion,
                });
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
                verifying.audit.status = "failed".to_owned();
                verifying.audit.summary = Some(reason.chars().take(240).collect());
                if verifying.was_pending {
                    restore_pending_after_failure(
                        &mut verifying.suggestion,
                        &verifying.previous_summary,
                        &reason,
                    );
                } else {
                    verifying.suggestion.status = SuggestionStatus::Dropped;
                    verifying.suggestion.acp_run_id = None;
                    verifying.suggestion.applied_at = None;
                    verifying.suggestion.outcome = Some(reason.chars().take(240).collect());
                }
                tailor
                    .persist
                    .audit_and_sug(verifying.audit, verifying.suggestion);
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
                    restore_pending_after_failure(
                        &mut pending.suggestion,
                        &pending.previous_summary,
                        err,
                    );
                } else {
                    pending.suggestion.status = SuggestionStatus::Dropped;
                    pending.suggestion.acp_run_id = None;
                    pending.suggestion.applied_at = None;
                    pending.suggestion.outcome = Some(format!("failed to start: {err}"));
                }
                tailor
                    .persist
                    .audit_and_sug(pending.audit, pending.suggestion);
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
                pending.suggestion.acp_run_id = None;
                pending.suggestion.applied_at = None;
                pending.suggestion.outcome = Some("cancelled: consent revoked".to_owned());
                tailor
                    .persist
                    .audit_and_sug(pending.audit, pending.suggestion);
                if let Some(id) = acp_run_id {
                    self.send_tailor_cancel(sender, &id);
                }
                return;
            }
            pending.audit.status = "running".to_owned();
            tailor
                .persist
                .audit_and_sug(pending.audit.clone(), pending.suggestion.clone());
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
            && tailor.active_model != actual
        {
            tailor.active_model = actual.to_owned();
            tailor.bump_consent_epoch();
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
                restore_pending_after_failure(
                    &mut pending.suggestion,
                    &pending.previous_summary,
                    status,
                );
            } else {
                pending.suggestion.status = SuggestionStatus::Dropped;
                pending.suggestion.acp_run_id = None;
                pending.suggestion.applied_at = None;
                pending.suggestion.outcome = Some(format!("dropped: {}", pending.audit.status));
            }
            tailor
                .persist
                .audit_and_sug(pending.audit, pending.suggestion);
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
            tailor
                .persist
                .audit_and_sug(pending.audit.clone(), pending.suggestion.clone());
            if let Some(key) = run_key {
                tailor.verifying_proposers.insert(key, VerifyingProposer {
                    audit: pending.audit,
                    suggestion: pending.suggestion,
                    was_pending: pending.was_pending,
                    previous_summary: pending.previous_summary,
                });
            }
        } else {
            // Read-only proposal (`TAILOR_SUGGESTER`): zero files were touched.
            // Card becomes Pending with Apply / Never actions.
            pending.suggestion.acp_run_id = None;
            pending.suggestion.applied_at = None;
            pending.suggestion.status = SuggestionStatus::Pending;
            tailor.persist.send(PersistOp::SaveSetting(
                "last_proposer_at".to_owned(),
                now.to_string(),
            ));
            tailor
                .persist
                .audit_and_sug(pending.audit, pending.suggestion);
        }
    }
}
