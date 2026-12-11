//! Hub-owned Tailor orchestration: single-timer idle mining, cross-app memory
//! promotion, and consent-gated writer/suggester/proposer runs over `provider:acp`.
//!
//! Main-thread discipline:
//! - Every SQLite read, miner pass, and `MemoryStore` file read/write runs on
//!   [`gpui::BackgroundExecutor`], never on the UI thread.
//! - All Tailor persistence writes go through one FIFO [`PersistQueue`] so
//!   older states can never overwrite newer finished states.
//! - Idle mining keeps at most ONE timer task alive, checking `last_input`
//!   instead of spawning a new task per input event, and keeps its handle
//!   until after background work completes.

use {
    super::{
        TAILOR_PROPOSER, TAILOR_SUGGESTER, TAILOR_WRITER, now_ms,
        persist::PersistQueue,
        prep::{
            PreparedProposer, PreparedWriter, extract_usage_ratio, prepare_proposer_on_bg,
            prepare_writer_on_bg, run_cross_app_mining,
        },
    },
    crate::app::*,
    gpui::{BackgroundExecutor, Task},
    moonframe_activity::{
        ActivityLog, Event, Via,
        memory::MemoryStore,
        tailor::{
            AgentRunKind, AgentRunRecord, GuardrailCheck, MAX_USAGE_RATIO, Suggestion,
            SuggestionSize, SuggestionStatus, can_run_writer,
        },
    },
    std::{
        collections::{BTreeMap, BTreeSet, HashMap},
        time::{Duration, Instant},
    },
};

/// Wait this long without user input before running idle miners (section 2.1).
const IDLE_MINE_DELAY: Duration = Duration::from_secs(60);
/// Minimum interval between automatic idle miner passes (1 hour).
const MINE_COOLDOWN_MS: i64 = 3_600_000;

/// Fixed host-authored prompts (untrusted memory text NEVER goes here; it is
/// passed solely inside ACP's nonce-fenced `context` payload).
const WRITER_START_PROMPT: &str =
    "Distil the untrusted usage aggregates in the fenced context into Tailor memory JSON updates.";
const SUGGESTER_START_PROMPT: &str = "Inspect the app folder (read-only) and draft one small, safe UI ergonomics proposal addressing the untrusted usage pattern in the fenced context. Do not edit files.";
const PROPOSER_START_PROMPT: &str = "Implement one small, safe UI ergonomics improvement in the app's writable folder addressing the untrusted usage pattern in the fenced context.";

pub(super) struct PendingWriter {
    pub(super) audit: AgentRunRecord,
    pub(super) allowed_signals: BTreeSet<String>,
    pub(super) cancel_requested: bool,
}

pub(super) struct PendingProposer {
    pub(super) sender: &'static str,
    pub(super) audit: AgentRunRecord,
    pub(super) suggestion: Suggestion,
    /// When `true`, ACP is editing the app (`Allow::TailorApp`) and we must
    /// wait for post-edit verification before marking `Applied`.
    pub(super) is_edit: bool,
    /// True when applying an existing `Pending` suggestion card.
    pub(super) was_pending: bool,
    /// Original proposal text restored if an Apply attempt fails.
    pub(super) previous_summary: String,
    pub(super) cancel_requested: bool,
}

pub(super) struct VerifyingProposer {
    pub(super) audit: AgentRunRecord,
    pub(super) suggestion: Suggestion,
    pub(super) was_pending: bool,
    pub(super) previous_summary: String,
}

enum AutoWork {
    // keep-sorted start
    None,
    Proposer(Box<PreparedProposer>),
    Writer(Box<PreparedWriter>),
    // keep-sorted end
}

/// Shared Tailor state owned by [`Hub`].
pub(in crate::app) struct TailorHub {
    pub(in crate::app) log: Arc<ActivityLog>,
    pub(super) persist: PersistQueue,
    pub(in crate::app) memory_dir: PathBuf,
    pub(in crate::app) user_memory_dir: PathBuf,
    pub(in crate::app) app_name: String,
    pub(in crate::app) active_agent: String,
    pub(in crate::app) active_model: String,
    pub(in crate::app) usage_ratio: Option<f64>,
    /// Monotonically incremented whenever consent, Tailor level, active agent,
    /// or active model changes, invalidating any in-flight background prep.
    pub(super) consent_epoch: u64,
    last_input: Instant,
    idle_task: Option<Task<()>>,
    pub(super) pending_writer: Option<PendingWriter>,
    pub(super) pending_proposer: Option<PendingProposer>,
    /// Editing proposer runs that finished and are awaiting ACP's `verified`
    /// result (`acp_run_id -> VerifyingProposer`).
    pub(super) verifying_proposers: HashMap<String, VerifyingProposer>,
    next_seq: u64,
}

impl TailorHub {
    /// Opens the profile's activity database when persistent state is enabled.
    pub(in crate::app) fn open(folders: &Folders, bg: BackgroundExecutor) -> Option<Self> {
        if folders.user.is_none() || crate::variants::running() {
            return None;
        }
        let profile = folders.profile.as_deref();
        let app_name = folders
            .profile
            .clone()
            .unwrap_or_else(|| paths::name().to_owned());
        let db_path = paths::activity(profile);
        let from_cask = folders.installed_from_cask();
        let log = match ActivityLog::open(&db_path, &app_name, from_cask) {
            Ok(log) => Arc::new(log),
            Err(error) => {
                tracing::warn!("activity log disabled: {error}");
                return None;
            },
        };
        let persist = PersistQueue::start(&bg, Arc::clone(&log));
        log.record(Event::new(&app_name, "host", Via::Window, "window:launch"));
        Some(Self {
            log,
            persist,
            memory_dir: paths::memory_dir(profile),
            user_memory_dir: paths::user_memory_dir(),
            app_name,
            active_agent: "claude".to_owned(),
            active_model: "default".to_owned(),
            usage_ratio: None,
            consent_epoch: 0,
            last_input: Instant::now(),
            idle_task: None,
            pending_writer: None,
            pending_proposer: None,
            verifying_proposers: HashMap::new(),
            next_seq: 1,
        })
    }

    #[cfg(all(test, unix, feature = "markdown"))]
    #[allow(clippy::expect_used)]
    pub(in crate::app) fn open_in_memory(bg: BackgroundExecutor) -> Self {
        let log =
            Arc::new(ActivityLog::in_memory("bench", false).expect("in-memory activity log opens"));
        let persist = PersistQueue::start(&bg, Arc::clone(&log));
        let dir = std::env::temp_dir().join("moonframe-tailor-bench");
        Self {
            log,
            persist,
            memory_dir: dir.join("memory"),
            user_memory_dir: dir.join("memory-user"),
            app_name: "bench".to_owned(),
            active_agent: "claude".to_owned(),
            active_model: "default".to_owned(),
            usage_ratio: None,
            consent_epoch: 0,
            last_input: Instant::now(),
            idle_task: None,
            pending_writer: None,
            pending_proposer: None,
            verifying_proposers: HashMap::new(),
            next_seq: 1,
        }
    }

    pub(super) fn bump_consent_epoch(&mut self) {
        self.consent_epoch = self.consent_epoch.wrapping_add(1);
    }

    /// Records the non-blocking `window:quit` event on the UI thread and
    /// returns a future that drains pending FIFO persistence writes and flushes
    /// the SQLite writer on the background executor.
    pub(in crate::app) fn begin_quit(
        &self,
        bg: BackgroundExecutor,
    ) -> impl Future<Output = ()> + use<> {
        self.log.record(Event::new(
            &self.app_name,
            "host",
            Via::Window,
            "window:quit",
        ));
        let log = Arc::clone(&self.log);
        let persist = self.persist.clone();
        async move {
            let _ = persist.flush().await;
            bg.spawn(async move {
                log.flush();
            })
            .await;
        }
    }

    /// Observes Make it yours (`feedback`) -> `provider:acp` sends to log
    /// start/undo metadata without ever touching prompt text (section 1.2/1.3).
    pub(in crate::app) fn observe_provider_send(
        &self,
        provider: &str,
        sender: &str,
        message: &Data,
    ) {
        if provider != "acp" || sender != moonframe_core::FEEDBACK {
            return;
        }
        let Data::Map(fields) = message else {
            return;
        };
        if fields.contains_key("start") {
            let mut ev = Event::new(&self.app_name, "feedback", Via::System, "acp:start");
            ev.msg_fields = vec!["start".to_owned()];
            self.log.record(ev);
        } else if let Some(Data::String(run_id)) = fields.get("undo") {
            let mut ev = Event::new(&self.app_name, "feedback", Via::System, "acp:undo");
            ev.instance = Some(run_id.clone());
            self.log.record(ev);
        }
    }

    fn next_id(&mut self, prefix: &str) -> String {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        format!("{prefix}-{}-{seq}", now_ms())
    }
}

impl Hub {
    /// Tracks active agent/model from `app.acp` and plan headroom from
    /// `app.usage` for consent validation (1.5) and usage guardrails (3.4).
    pub(in crate::app) fn observe_tailor_published(&mut self, provider: &str, data: &Data) {
        let Some(tailor) = self.tailor.as_mut() else {
            return;
        };
        if provider == "acp" {
            let Data::Map(fields) = data else {
                return;
            };
            let prev_agent = tailor.active_agent.clone();
            let prev_model = tailor.active_model.clone();
            if let Some(Data::String(agent)) = fields.get("agent")
                && !agent.is_empty()
            {
                tailor.active_agent = agent.clone();
            }
            let agent_changed = tailor.active_agent != prev_agent;
            let mut found_model: Option<String> = None;
            if let Some(Data::List(runs)) = fields.get("runs") {
                for entry in runs {
                    let Data::Map(run) = entry else {
                        continue;
                    };
                    if found_model.is_none()
                        && matches!(run.get("agent"), Some(Data::String(a)) if a == &tailor.active_agent)
                        && let Some(Data::String(model)) = run.get("model")
                        && !model.is_empty()
                    {
                        found_model = Some(model.clone());
                    }
                    // Fallback if an edit being verified was undone before our
                    // `verified` reply arrived.
                    if let Some(Data::String(run_id)) = run.get("id")
                        && matches!(run.get("undone"), Some(Data::Bool(true)))
                        && let Some(mut verifying) = tailor.verifying_proposers.remove(run_id)
                    {
                        let warn = data_str(run, "warning")
                            .unwrap_or("change failed app check and was undone");
                        verifying.audit.status = "failed".to_owned();
                        verifying.audit.summary = Some(warn.chars().take(240).collect());
                        if verifying.was_pending {
                            restore_pending_after_failure(
                                &mut verifying.suggestion,
                                &verifying.previous_summary,
                                warn,
                            );
                        } else {
                            verifying.suggestion.status = SuggestionStatus::Dropped;
                            verifying.suggestion.acp_run_id = None;
                            verifying.suggestion.applied_at = None;
                            verifying.suggestion.outcome = Some(warn.chars().take(240).collect());
                        }
                        tailor
                            .persist
                            .audit_and_sug(verifying.audit, verifying.suggestion);
                    }
                }
            }
            if let Some(model) = found_model {
                tailor.active_model = model;
            } else if agent_changed {
                tailor.active_model = "default".to_owned();
            }
            if tailor.active_agent != prev_agent || tailor.active_model != prev_model {
                tailor.bump_consent_epoch();
            }
        } else if provider == "usage" {
            tailor.usage_ratio = extract_usage_ratio(data);
        }
    }

    /// Schedules ONE reusable 60 s idle timer after user input. Subsequent
    /// inputs only bump `last_input` without spawning extra timers or tasks.
    /// Keeps `idle_task` alive until after background mining and its final Hub
    /// update complete so GPUI never self-cancels the continuation.
    pub(in crate::app) fn note_activity(&mut self, cx: &mut Context<Self>) {
        let Some(tailor) = self.tailor.as_mut() else {
            return;
        };
        if !tailor.log.is_recording() {
            return;
        }
        tailor.last_input = Instant::now();
        if tailor.idle_task.is_some() {
            return;
        }
        self.schedule_idle_timer(cx);
    }

    fn schedule_idle_timer(&mut self, cx: &mut Context<Self>) {
        let Some(tailor) = self.tailor.as_mut() else {
            return;
        };
        if !tailor.log.is_recording() {
            return;
        }
        let log = tailor.log.clone();
        let memory_dir = tailor.memory_dir.clone();
        let user_memory_dir = tailor.user_memory_dir.clone();
        tailor.idle_task = Some(cx.spawn(async move |hub, cx| {
            // 1. Wait for an initial quiet window before mining.
            loop {
                let remaining = hub
                    .read_with(cx, |hub, _| {
                        let tailor = hub.tailor.as_ref()?;
                        if !tailor.log.is_recording() {
                            return None;
                        }
                        Some(IDLE_MINE_DELAY.saturating_sub(tailor.last_input.elapsed()))
                    })
                    .ok()
                    .flatten();
                match remaining {
                    None => {
                        let _ = hub.update(cx, |hub, _| {
                            if let Some(tailor) = hub.tailor.as_mut() {
                                tailor.idle_task = None;
                            }
                        });
                        return;
                    },
                    Some(rem) if !rem.is_zero() => {
                        cx.background_executor().timer(rem).await;
                    },
                    Some(_) => break,
                }
            }

            // 2. Run deterministic miners off the UI thread (once per cooldown).
            let log_for_mine = log.clone();
            let mem_for_mine = memory_dir.clone();
            let user_for_mine = user_memory_dir.clone();
            let report = cx
                .background_executor()
                .spawn(async move {
                    let now = now_ms();
                    let settings = log_for_mine.settings();
                    if settings
                        .last_mined_at
                        .is_some_and(|last| now.saturating_sub(last) < MINE_COOLDOWN_MS)
                    {
                        return None;
                    }
                    let store = MemoryStore::new(mem_for_mine.clone());
                    let report = log_for_mine.run_miners(&store);
                    run_cross_app_mining(&mem_for_mine, &user_for_mine);
                    Some(report)
                })
                .await;

            let Some(report) = report else {
                let _ = hub.update(cx, |hub, _| {
                    if let Some(tailor) = hub.tailor.as_mut() {
                        tailor.idle_task = None;
                    }
                });
                return;
            };

            // 3. Prepare and launch automatic agent work only when quiet. If
            //    user input or a devtools mutation (such as Never / Reject /
            //    Revoke) happens while mining or preparing, drop any stale
            //    preparation, wait for the next quiet window, and re-prepare
            //    fresh from current MemoryStore and suggestions without hitting
            //    the one-hour `last_mined_at` cooldown.
            let report = Arc::new(report);
            loop {
                loop {
                    let remaining = hub
                        .read_with(cx, |hub, _| {
                            let tailor = hub.tailor.as_ref()?;
                            if !tailor.log.is_recording() {
                                return None;
                            }
                            Some(IDLE_MINE_DELAY.saturating_sub(tailor.last_input.elapsed()))
                        })
                        .ok()
                        .flatten();
                    match remaining {
                        None => {
                            let _ = hub.update(cx, |hub, _| {
                                if let Some(tailor) = hub.tailor.as_mut() {
                                    tailor.idle_task = None;
                                }
                            });
                            return;
                        },
                        Some(rem) if !rem.is_zero() => {
                            cx.background_executor().timer(rem).await;
                        },
                        Some(_) => break,
                    }
                }

                let snapshot = hub
                    .read_with(cx, |hub, _| {
                        let tailor = hub.tailor.as_ref()?;
                        if !tailor.log.is_recording() {
                            return None;
                        }
                        Some((
                            tailor.active_agent.clone(),
                            tailor.active_model.clone(),
                            tailor.usage_ratio,
                            tailor.consent_epoch,
                            tailor.pending_writer.is_none(),
                            tailor.pending_proposer.is_none(),
                        ))
                    })
                    .ok()
                    .flatten();
                let Some((agent, model, usage_ratio, consent_epoch, can_write, can_propose)) =
                    snapshot
                else {
                    let _ = hub.update(cx, |hub, _| {
                        if let Some(tailor) = hub.tailor.as_mut() {
                            tailor.idle_task = None;
                        }
                    });
                    return;
                };

                let log_for_prep = log.clone();
                let mem_for_prep = memory_dir.clone();
                let report_for_prep = Arc::clone(&report);
                let work = cx
                    .background_executor()
                    .spawn(async move {
                        let now = now_ms();
                        let settings = log_for_prep.settings();
                        if can_write
                            && can_run_writer(
                                &settings,
                                &agent,
                                &model,
                                usage_ratio,
                                !report_for_prep.findings.is_empty(),
                                now,
                            ) == GuardrailCheck::Allowed
                        {
                            return AutoWork::Writer(Box::new(prepare_writer_on_bg(
                                &log_for_prep,
                                &mem_for_prep,
                                &report_for_prep,
                                consent_epoch,
                            )));
                        }
                        if can_propose
                            && let Ok(prepared) = prepare_proposer_on_bg(
                                &log_for_prep,
                                &mem_for_prep,
                                false,
                                None,
                                &agent,
                                &model,
                                usage_ratio,
                                consent_epoch,
                                now,
                            )
                        {
                            return AutoWork::Proposer(Box::new(prepared));
                        }
                        AutoWork::None
                    })
                    .await;

                if matches!(work, AutoWork::None) {
                    let _ = hub.update(cx, |hub, _| {
                        if let Some(tailor) = hub.tailor.as_mut() {
                            tailor.idle_task = None;
                        }
                    });
                    return;
                }

                let retry = hub
                    .update(cx, |hub, _| {
                        let Some(tailor) = hub.tailor.as_mut() else {
                            return false;
                        };
                        if !tailor.log.is_recording() {
                            tailor.idle_task = None;
                            return false;
                        }
                        let still_idle = tailor.last_input.elapsed() >= IDLE_MINE_DELAY;
                        let fresh_state = tailor.consent_epoch == consent_epoch;
                        if !still_idle || !fresh_state {
                            return true;
                        }
                        match work {
                            AutoWork::None => {},
                            AutoWork::Writer(prepared) => {
                                let _ = hub.start_prepared_writer(*prepared);
                            },
                            AutoWork::Proposer(prepared) => {
                                let _ = hub.start_prepared_proposer(*prepared);
                            },
                        }
                        if let Some(tailor) = hub.tailor.as_mut() {
                            tailor.idle_task = None;
                        }
                        false
                    })
                    .unwrap_or(false);
                if !retry {
                    return;
                }
            }
        }));
    }

    /// Bumps Tailor's consent epoch so any in-flight background preparation
    /// sees stale consent and is rejected on return.
    pub(super) fn bump_tailor_consent_epoch(&mut self) {
        if let Some(tailor) = self.tailor.as_mut() {
            tailor.bump_consent_epoch();
        }
    }

    /// Cancels any active Tailor writer/suggester/proposer runs, bumps the
    /// consent epoch to reject in-flight background preparations, and undoes
    /// unverified edits immediately when consent is revoked or level set to Off.
    pub(in crate::app) fn cancel_active_tailor_runs(&mut self) {
        let mut to_cancel: Vec<(&'static str, String)> = Vec::new();
        let mut to_undo: Vec<String> = Vec::new();
        let now = now_ms();

        if let Some(tailor) = self.tailor.as_mut() {
            tailor.bump_consent_epoch();
            if let Some(mut pending) = tailor.pending_writer.take() {
                if let Some(run_id) = pending.audit.acp_run_id.clone() {
                    to_cancel.push((TAILOR_WRITER, run_id));
                    pending.audit.finished_at = Some(now);
                    pending.audit.status = "cancelled".to_owned();
                    pending.audit.summary = Some("cancelled: consent revoked".to_owned());
                    tailor.persist.audit(pending.audit);
                } else {
                    pending.cancel_requested = true;
                    tailor.pending_writer = Some(pending);
                }
            }
            if let Some(mut pending) = tailor.pending_proposer.take() {
                if let Some(run_id) = pending.audit.acp_run_id.clone() {
                    to_cancel.push((pending.sender, run_id));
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
                } else {
                    pending.cancel_requested = true;
                    tailor.pending_proposer = Some(pending);
                }
            }
            for (run_id, mut verifying) in tailor.verifying_proposers.drain() {
                to_undo.push(run_id);
                verifying.audit.status = "cancelled".to_owned();
                verifying.audit.summary = Some("cancelled: consent revoked".to_owned());
                verifying.suggestion.status = SuggestionStatus::Dropped;
                verifying.suggestion.acp_run_id = None;
                verifying.suggestion.applied_at = None;
                verifying.suggestion.outcome = Some("cancelled: consent revoked".to_owned());
                tailor
                    .persist
                    .audit_and_sug(verifying.audit, verifying.suggestion);
            }
        }

        for (sender, run_id) in to_cancel {
            self.send_tailor_cancel(sender, &run_id);
        }
        for run_id in to_undo {
            self.undo_tailor_run(&run_id);
        }
    }

    pub(super) fn send_tailor_cancel(&mut self, sender: &str, acp_run_id: &str) {
        let msg = Data::Map(BTreeMap::from([(
            "cancel".to_owned(),
            Data::from(acp_run_id),
        )]));
        let _ = self.send_provider("acp", sender, msg);
    }

    /// Starts a pre-prepared Tailor writer run (`Allow::None`) over `provider:acp`.
    pub(super) fn start_prepared_writer(
        &mut self,
        prepared: PreparedWriter,
    ) -> Result<String, String> {
        let Some(tailor) = self.tailor.as_mut() else {
            return Err("activity log is not active".to_owned());
        };
        if prepared.consent_epoch != tailor.consent_epoch {
            return Err("consent or model changed while preparing; retry".to_owned());
        }
        if tailor.pending_writer.is_some() {
            return Err("a writer run is already in progress".to_owned());
        }
        if !prepared
            .settings
            .agent_authorized(&tailor.active_agent, &tailor.active_model)
        {
            return Err("grant agent consent for the current agent and model first".to_owned());
        }
        if let Some(ratio) = tailor.usage_ratio
            && ratio >= MAX_USAGE_RATIO
        {
            return Err("stopped: plan usage limit is near".to_owned());
        }
        let audit_id = tailor.next_id("writer");
        let now = now_ms();
        let agent = tailor.active_agent.clone();
        let model = tailor.active_model.clone();
        let initial_envelope = serde_json::json!({
            "start": WRITER_START_PROMPT,
            "agent": agent,
            "expected_model": model,
            "instructions": prepared.instructions,
            "context": { "tailor_aggregates": prepared.context_json },
        })
        .to_string();
        let audit = AgentRunRecord {
            id: audit_id.clone(),
            kind: AgentRunKind::Writer,
            app: tailor.app_name.clone(),
            agent: agent.clone(),
            model: model.clone(),
            started_at: now,
            finished_at: None,
            status: "starting".to_owned(),
            exact_input: initial_envelope,
            summary: None,
            acp_run_id: None,
        };
        tailor.persist.audit(audit.clone());
        tailor.pending_writer = Some(PendingWriter {
            audit,
            allowed_signals: prepared.allowed_signals,
            cancel_requested: false,
        });

        let msg = Data::Map(BTreeMap::from([
            ("start".to_owned(), Data::from(WRITER_START_PROMPT)),
            ("id".to_owned(), Data::from(audit_id.as_str())),
            ("agent".to_owned(), Data::from(agent)),
            ("expected_model".to_owned(), Data::from(model)),
            ("instructions".to_owned(), Data::from(prepared.instructions)),
            (
                "context".to_owned(),
                Data::Map(BTreeMap::from([(
                    "tailor_aggregates".to_owned(),
                    Data::from(prepared.context_json),
                )])),
            ),
        ]));
        if let Err(err) = self.send_provider("acp", TAILOR_WRITER, msg) {
            if let Some(tailor) = self.tailor.as_mut()
                && let Some(mut failed) = tailor.pending_writer.take()
            {
                failed.audit.finished_at = Some(now_ms());
                failed.audit.status = "failed".to_owned();
                failed.audit.summary = Some(err.clone());
                tailor.persist.audit(failed.audit);
            }
            return Err(err);
        }
        Ok(audit_id)
    }

    /// Starts a pre-prepared Tailor suggester (`Allow::ReadApp`, read-only) or
    /// proposer (`Allow::TailorApp`, edits app) run over `provider:acp`.
    pub(super) fn start_prepared_proposer(
        &mut self,
        prepared: PreparedProposer,
    ) -> Result<String, String> {
        let Some(tailor) = self.tailor.as_mut() else {
            return Err("activity log is not active".to_owned());
        };
        if prepared.consent_epoch != tailor.consent_epoch {
            return Err("consent or model changed while preparing; retry".to_owned());
        }
        if tailor.pending_proposer.is_some() {
            return Err("a proposer run is already in progress".to_owned());
        }
        if !prepared
            .settings
            .agent_authorized(&tailor.active_agent, &tailor.active_model)
        {
            return Err("grant agent consent for the current agent and model first".to_owned());
        }
        if let Some(ratio) = tailor.usage_ratio
            && ratio >= MAX_USAGE_RATIO
        {
            return Err("stopped: plan usage limit is near".to_owned());
        }
        let sender = if prepared.is_edit {
            TAILOR_PROPOSER
        } else {
            TAILOR_SUGGESTER
        };
        let start_prompt = if prepared.is_edit {
            PROPOSER_START_PROMPT
        } else {
            SUGGESTER_START_PROMPT
        };
        let audit_id = tailor.next_id("proposer");
        let now = now_ms();
        let agent = tailor.active_agent.clone();
        let model = tailor.active_model.clone();
        let was_pending = prepared.existing_suggestion.is_some();
        let previous_summary = prepared
            .existing_suggestion
            .as_ref()
            .map(|s| s.change_summary.clone())
            .unwrap_or_default();
        let suggestion = match prepared.existing_suggestion {
            Some(mut existing) => {
                existing.status = SuggestionStatus::Applying;
                existing.acp_run_id = None;
                existing.applied_at = None;
                existing.change_summary = "Applying change with your agent…".to_owned();
                existing.outcome = None;
                existing
            },
            None => {
                let sug_id = tailor.next_id("sug");
                let size = prepared
                    .candidate
                    .size
                    .as_deref()
                    .and_then(SuggestionSize::parse)
                    .map(|s| match s {
                        SuggestionSize::Setting => SuggestionSize::Small,
                        other => other,
                    })
                    .unwrap_or(SuggestionSize::Small);
                Suggestion {
                    id: sug_id,
                    memory_name: prepared.candidate.name.clone(),
                    app: tailor.app_name.clone(),
                    title: prepared
                        .candidate
                        .suggest
                        .clone()
                        .unwrap_or_else(|| prepared.candidate.description.clone()),
                    observed: prepared.candidate.description.clone(),
                    change_summary: if prepared.is_edit {
                        "Applying change with your agent…".to_owned()
                    } else {
                        "Drafting suggestion with your agent…".to_owned()
                    },
                    size,
                    signal_key: prepared
                        .candidate
                        .signal_key
                        .clone()
                        .unwrap_or_else(|| prepared.candidate.name.clone()),
                    baseline_rate: prepared
                        .candidate
                        .baseline_rate
                        .unwrap_or(prepared.candidate.confidence),
                    acp_run_id: None,
                    before_shot: None,
                    after_shot: None,
                    status: if prepared.is_edit {
                        SuggestionStatus::Applying
                    } else {
                        SuggestionStatus::Pending
                    },
                    created_at: now,
                    applied_at: None,
                    measured_at: None,
                    outcome: None,
                }
            },
        };
        let sug_id = suggestion.id.clone();
        let initial_envelope = serde_json::json!({
            "start": start_prompt,
            "agent": agent,
            "expected_model": model,
            "app": true,
            "instructions": prepared.instructions,
            "context": { "tailor_memory": prepared.context_json },
        })
        .to_string();
        let audit = AgentRunRecord {
            id: audit_id.clone(),
            kind: AgentRunKind::Proposer,
            app: tailor.app_name.clone(),
            agent: agent.clone(),
            model: model.clone(),
            started_at: now,
            finished_at: None,
            status: "starting".to_owned(),
            exact_input: initial_envelope,
            summary: Some(prepared.candidate.name.clone()),
            acp_run_id: None,
        };
        tailor
            .persist
            .audit_and_sug(audit.clone(), suggestion.clone());
        tailor.pending_proposer = Some(PendingProposer {
            sender,
            audit,
            suggestion,
            is_edit: prepared.is_edit,
            was_pending,
            previous_summary,
            cancel_requested: false,
        });

        let msg = Data::Map(BTreeMap::from([
            ("start".to_owned(), Data::from(start_prompt)),
            ("id".to_owned(), Data::from(audit_id.as_str())),
            ("agent".to_owned(), Data::from(agent)),
            ("expected_model".to_owned(), Data::from(model)),
            ("app".to_owned(), Data::Bool(true)),
            ("instructions".to_owned(), Data::from(prepared.instructions)),
            (
                "context".to_owned(),
                Data::Map(BTreeMap::from([(
                    "tailor_memory".to_owned(),
                    Data::from(prepared.context_json),
                )])),
            ),
        ]));
        if let Err(err) = self.send_provider("acp", sender, msg) {
            if let Some(tailor) = self.tailor.as_mut()
                && let Some(mut failed) = tailor.pending_proposer.take()
            {
                failed.audit.finished_at = Some(now_ms());
                failed.audit.status = "failed".to_owned();
                failed.audit.summary = Some(err.clone());
                if failed.was_pending {
                    restore_pending_after_failure(
                        &mut failed.suggestion,
                        &failed.previous_summary,
                        &err,
                    );
                } else {
                    failed.suggestion.status = SuggestionStatus::Dropped;
                    failed.suggestion.acp_run_id = None;
                    failed.suggestion.applied_at = None;
                    failed.suggestion.outcome = Some(format!("failed to start: {err}"));
                }
                tailor
                    .persist
                    .audit_and_sug(failed.audit, failed.suggestion);
            }
            return Err(err);
        }
        Ok(sug_id)
    }

    /// Asks `provider:acp` to undo a Tailor proposer run via its `history` mark.
    pub(in crate::app) fn undo_tailor_run(&mut self, acp_run_id: &str) {
        let msg = Data::Map(BTreeMap::from([(
            "undo".to_owned(),
            Data::from(acp_run_id),
        )]));
        let _ = self.send_provider("acp", TAILOR_PROPOSER, msg);
    }
}

/// Restores a previously `Pending` card after a failed Apply attempt so the
/// user still sees the drafted proposal and can retry Apply cleanly.
pub(super) fn restore_pending_after_failure(
    sug: &mut Suggestion,
    previous_summary: &str,
    reason: &str,
) {
    sug.status = SuggestionStatus::Pending;
    sug.acp_run_id = None;
    sug.applied_at = None;
    if !previous_summary.is_empty() {
        sug.change_summary = previous_summary.to_owned();
    }
    sug.outcome = Some(format!(
        "apply failed: {}",
        reason.chars().take(200).collect::<String>()
    ));
}

pub(super) fn data_str<'a>(fields: &'a BTreeMap<String, Data>, key: &str) -> Option<&'a str> {
    match fields.get(key) {
        Some(Data::String(s)) => Some(s.as_str()),
        _ => None,
    }
}
