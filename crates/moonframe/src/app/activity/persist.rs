//! Strictly FIFO background persistence queue for [`super::tailor::TailorHub`].
//!
//! Enqueuing from the UI thread is non-blocking (`unbounded_send`), while a
//! single background worker drains every [`PersistOp`] sequentially onto
//! `ActivityLog` and `MemoryStore`. Earlier `starting`/`running`/`Checking`
//! saves can therefore never overtake and overwrite later `done`/`Applied`/
//! `Dropped`/`cancelled` states.

use {
    super::gpui::BackgroundExecutor,
    futures::{StreamExt as _, channel::mpsc::UnboundedSender},
    moonframe_activity::{
        ActivityLog,
        memory::{MemoryStore, MemoryType},
        miners::format_date,
        tailor::{AgentRunRecord, Suggestion, SuggestionStatus, parse_writer_output},
    },
    std::{collections::BTreeSet, path::PathBuf, sync::Arc},
};

pub(super) enum PersistOp {
    // keep-sorted start
    Audit(AgentRunRecord),
    AuditAndSuggestion(AgentRunRecord, Suggestion),
    FinishWriter {
        memory_dir: PathBuf,
        app_name: String,
        agent: String,
        model: String,
        ok: bool,
        message: String,
        now: i64,
        allowed_signals: BTreeSet<String>,
        audit: AgentRunRecord,
    },
    Flush(futures::channel::oneshot::Sender<()>),
    SaveSetting(String, String),
    VerifyProposer {
        agent: String,
        model: String,
        now: i64,
        audit: AgentRunRecord,
        suggestion: Suggestion,
    },
    // keep-sorted end
}

/// Handle to the single FIFO persistence worker for a [`super::tailor::TailorHub`].
#[derive(Clone)]
pub(super) struct PersistQueue {
    tx: UnboundedSender<PersistOp>,
}

impl PersistQueue {
    pub(super) fn start(bg: &BackgroundExecutor, log: Arc<ActivityLog>) -> Self {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<PersistOp>();
        bg.spawn(async move {
            while let Some(op) = rx.next().await {
                match op {
                    PersistOp::Audit(audit) => log.upsert_agent_run(audit),
                    PersistOp::AuditAndSuggestion(audit, sug) => {
                        log.upsert_agent_run(audit);
                        log.upsert_suggestion(sug);
                    },
                    PersistOp::SaveSetting(key, value) => log.save_setting(&key, &value),
                    PersistOp::FinishWriter {
                        memory_dir,
                        app_name,
                        agent,
                        model,
                        ok,
                        message,
                        now,
                        allowed_signals,
                        mut audit,
                    } => {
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
                                    && matches!(
                                        existing.kind,
                                        MemoryType::Rejected | MemoryType::Done
                                    )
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
                    },
                    PersistOp::VerifyProposer {
                        agent,
                        model,
                        now,
                        mut audit,
                        mut suggestion,
                    } => {
                        if !log.settings().agent_authorized(&agent, &model) {
                            suggestion.status = SuggestionStatus::Dropped;
                            suggestion.applied_at = None;
                            suggestion.outcome = Some("cancelled: consent revoked".to_owned());
                            audit.status = "cancelled".to_owned();
                        } else {
                            log.save_setting("last_proposer_at", &now.to_string());
                        }
                        log.upsert_agent_run(audit);
                        log.upsert_suggestion(suggestion);
                    },
                    PersistOp::Flush(done) => {
                        log.flush();
                        let _ = done.send(());
                    },
                }
            }
        })
        .detach();
        Self { tx }
    }

    pub(super) fn send(&self, op: PersistOp) {
        let _ = self.tx.unbounded_send(op);
    }

    pub(super) fn audit(&self, audit: AgentRunRecord) {
        self.send(PersistOp::Audit(audit));
    }

    pub(super) fn audit_and_sug(&self, audit: AgentRunRecord, sug: Suggestion) {
        self.send(PersistOp::AuditAndSuggestion(audit, sug));
    }

    pub(super) fn flush(&self) -> futures::channel::oneshot::Receiver<()> {
        let (tx, rx) = futures::channel::oneshot::channel();
        self.send(PersistOp::Flush(tx));
        rx
    }
}
