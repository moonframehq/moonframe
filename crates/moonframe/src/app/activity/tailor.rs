//! Hub-owned Tailor orchestration: single-timer idle mining, cross-app memory
//! promotion, and consent-gated writer/suggester/proposer runs over `provider:acp`.
//!
//! Main-thread discipline:
//! - Every SQLite read, miner pass, and `MemoryStore` file read/write runs on
//!   [`gpui::BackgroundExecutor`], never on the UI thread.
//! - Idle mining keeps at most ONE timer task alive, checking `last_input`
//!   instead of spawning a new task per input event.

use {
    super::{TAILOR_PROPOSER, TAILOR_SUGGESTER, TAILOR_WRITER, now_ms},
    crate::app::*,
    gpui::{BackgroundExecutor, Task},
    moonframe_activity::{
        ActivityLog, Event, Via,
        memory::{Memory, MemoryStore, MemoryType, mine_cross_app},
        miners::{MinedReport, format_date},
        tailor::{
            AgentRunKind, AgentRunRecord, GuardrailCheck, MAX_USAGE_RATIO, Suggestion,
            SuggestionSize, SuggestionStatus, TailorLevel, TailorSettings, build_proposer_prompt,
            build_suggester_prompt, build_writer_prompt, can_run_proposer, can_run_writer,
            pick_candidate,
        },
    },
    std::{
        collections::{BTreeMap, BTreeSet, HashMap},
        path::Path,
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
    /// True when retrying/applying an existing `Pending` suggestion card.
    pub(super) was_pending: bool,
    pub(super) cancel_requested: bool,
}

/// Writer run payload prepared off the main thread.
pub(super) struct PreparedWriter {
    pub(super) instructions: String,
    pub(super) context_json: String,
    pub(super) allowed_signals: BTreeSet<String>,
    pub(super) settings: TailorSettings,
}

/// Suggester/proposer run payload prepared off the main thread.
pub(super) struct PreparedProposer {
    pub(super) is_edit: bool,
    pub(super) existing_suggestion: Option<Suggestion>,
    pub(super) candidate: Memory,
    pub(super) instructions: String,
    pub(super) context_json: String,
    pub(super) settings: TailorSettings,
}

enum AutoWork {
    None,
    Writer(Box<PreparedWriter>),
    Proposer(Box<PreparedProposer>),
}

/// Shared Tailor state owned by [`Hub`].
pub(in crate::app) struct TailorHub {
    pub(in crate::app) log: Arc<ActivityLog>,
    pub(in crate::app) bg: BackgroundExecutor,
    pub(in crate::app) memory_dir: PathBuf,
    pub(in crate::app) user_memory_dir: PathBuf,
    pub(in crate::app) app_name: String,
    pub(in crate::app) active_agent: String,
    pub(in crate::app) active_model: String,
    pub(in crate::app) usage_ratio: Option<f64>,
    last_input: Instant,
    idle_task: Option<Task<()>>,
    pub(super) pending_writer: Option<PendingWriter>,
    pub(super) pending_proposer: Option<PendingProposer>,
    /// Editing proposer runs that finished and are awaiting ACP's `verified`
    /// result (`acp_run_id -> (audit, suggestion)`).
    pub(super) verifying_proposers: HashMap<String, (AgentRunRecord, Suggestion)>,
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
        log.record(Event::new(&app_name, "host", Via::Window, "window:launch"));
        Some(Self {
            log,
            bg,
            memory_dir: paths::memory_dir(profile),
            user_memory_dir: paths::user_memory_dir(),
            app_name,
            active_agent: "claude".to_owned(),
            active_model: "default".to_owned(),
            usage_ratio: None,
            last_input: Instant::now(),
            idle_task: None,
            pending_writer: None,
            pending_proposer: None,
            verifying_proposers: HashMap::new(),
            next_seq: 1,
        })
    }

    pub(in crate::app) fn record_quit(&self) {
        self.log.record(Event::new(
            &self.app_name,
            "host",
            Via::Window,
            "window:quit",
        ));
        self.log.flush();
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
                        && let Some((mut audit, mut sug)) =
                            tailor.verifying_proposers.remove(run_id)
                    {
                        let warn = data_str(run, "warning")
                            .unwrap_or("change failed app check and was undone");
                        audit.status = "failed".to_owned();
                        audit.summary = Some(warn.chars().take(240).collect());
                        sug.status = SuggestionStatus::Dropped;
                        sug.outcome = Some(warn.chars().take(240).collect());
                        persist_audit_and_sug(&tailor.bg, &tailor.log, audit, sug);
                    }
                }
            }
            if let Some(model) = found_model {
                tailor.active_model = model;
            } else if agent_changed {
                tailor.active_model = "default".to_owned();
            }
        } else if provider == "usage" {
            tailor.usage_ratio = extract_usage_ratio(data);
        }
    }

    /// Schedules ONE reusable 60 s idle timer after user input. Subsequent
    /// inputs only bump `last_input` without spawning extra timers or tasks.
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
        let log = tailor.log.clone();
        let memory_dir = tailor.memory_dir.clone();
        let user_memory_dir = tailor.user_memory_dir.clone();
        tailor.idle_task = Some(cx.spawn(async move |hub, cx| {
            loop {
                let remaining = hub
                    .read_with(cx, |hub, _| {
                        hub.tailor
                            .as_ref()
                            .map(|t| IDLE_MINE_DELAY.saturating_sub(t.last_input.elapsed()))
                    })
                    .ok()
                    .flatten();
                match remaining {
                    None => return,
                    Some(rem) if !rem.is_zero() => {
                        cx.background_executor().timer(rem).await;
                    },
                    Some(_) => break,
                }
            }
            let snapshot = hub
                .update(cx, |hub, _| {
                    let tailor = hub.tailor.as_mut()?;
                    tailor.idle_task = None;
                    Some((
                        tailor.active_agent.clone(),
                        tailor.active_model.clone(),
                        tailor.usage_ratio,
                        tailor.pending_writer.is_none(),
                        tailor.pending_proposer.is_none(),
                    ))
                })
                .ok()
                .flatten();
            let Some((agent, model, usage_ratio, can_write, can_propose)) = snapshot else {
                return;
            };
            let work = cx
                .background_executor()
                .spawn(async move {
                    let now = now_ms();
                    let settings = log.settings();
                    if settings
                        .last_mined_at
                        .is_some_and(|last| now.saturating_sub(last) < MINE_COOLDOWN_MS)
                    {
                        return AutoWork::None;
                    }
                    let store = MemoryStore::new(memory_dir.clone());
                    let report = log.run_miners(&store);
                    run_cross_app_mining(&memory_dir, &user_memory_dir);
                    let settings = log.settings();
                    if can_write
                        && can_run_writer(
                            &settings,
                            &agent,
                            &model,
                            usage_ratio,
                            !report.findings.is_empty(),
                            now,
                        ) == GuardrailCheck::Allowed
                    {
                        return AutoWork::Writer(Box::new(prepare_writer_on_bg(
                            &log,
                            &memory_dir,
                            &report,
                        )));
                    }
                    if can_propose
                        && let Ok(prepared) = prepare_proposer_on_bg(
                            &log,
                            &memory_dir,
                            false,
                            None,
                            &agent,
                            &model,
                            usage_ratio,
                            now,
                        )
                    {
                        return AutoWork::Proposer(Box::new(prepared));
                    }
                    AutoWork::None
                })
                .await;
            let _ = hub.update(cx, |hub, _| match work {
                AutoWork::None => {},
                AutoWork::Writer(prepared) => {
                    let _ = hub.start_prepared_writer(*prepared);
                },
                AutoWork::Proposer(prepared) => {
                    let _ = hub.start_prepared_proposer(*prepared);
                },
            });
        }));
    }

    /// Cancels any active Tailor writer/suggester/proposer runs and undoes
    /// unverified edits immediately when consent is revoked or level set to Off.
    pub(in crate::app) fn cancel_active_tailor_runs(&mut self) {
        let mut to_cancel: Vec<(&'static str, String)> = Vec::new();
        let mut to_undo: Vec<String> = Vec::new();
        let now = now_ms();

        if let Some(tailor) = self.tailor.as_mut() {
            if let Some(mut pending) = tailor.pending_writer.take() {
                if let Some(run_id) = pending.audit.acp_run_id.clone() {
                    to_cancel.push((TAILOR_WRITER, run_id));
                    pending.audit.finished_at = Some(now);
                    pending.audit.status = "cancelled".to_owned();
                    pending.audit.summary = Some("cancelled: consent revoked".to_owned());
                    persist_audit(&tailor.bg, &tailor.log, pending.audit);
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
                    pending.suggestion.outcome = Some("cancelled: consent revoked".to_owned());
                    persist_audit_and_sug(
                        &tailor.bg,
                        &tailor.log,
                        pending.audit,
                        pending.suggestion,
                    );
                } else {
                    pending.cancel_requested = true;
                    tailor.pending_proposer = Some(pending);
                }
            }
            for (run_id, (mut audit, mut sug)) in tailor.verifying_proposers.drain() {
                to_undo.push(run_id);
                audit.status = "cancelled".to_owned();
                audit.summary = Some("cancelled: consent revoked".to_owned());
                sug.status = SuggestionStatus::Dropped;
                sug.outcome = Some("cancelled: consent revoked".to_owned());
                persist_audit_and_sug(&tailor.bg, &tailor.log, audit, sug);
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
        persist_audit(&tailor.bg, &tailor.log, audit.clone());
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
                persist_audit(&tailor.bg, &tailor.log, failed.audit);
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
        let suggestion = match prepared.existing_suggestion {
            Some(mut existing) => {
                existing.status = SuggestionStatus::Applying;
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
        persist_audit_and_sug(&tailor.bg, &tailor.log, audit.clone(), suggestion.clone());
        tailor.pending_proposer = Some(PendingProposer {
            sender,
            audit,
            suggestion,
            is_edit: prepared.is_edit,
            was_pending,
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
                    failed.suggestion.status = SuggestionStatus::Pending;
                    failed.suggestion.outcome = Some(format!("apply failed: {err}"));
                } else {
                    failed.suggestion.status = SuggestionStatus::Dropped;
                    failed.suggestion.outcome = Some(format!("failed to start: {err}"));
                }
                persist_audit_and_sug(&tailor.bg, &tailor.log, failed.audit, failed.suggestion);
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

/// Prepares a Tailor writer prompt and allow-listed signal keys off the main thread.
pub(super) fn prepare_writer_on_bg(
    log: &ActivityLog,
    memory_dir: &Path,
    report: &MinedReport,
) -> PreparedWriter {
    let settings = log.settings();
    let store = MemoryStore::new(memory_dir.to_owned());
    let memories = store.list();
    let mut allowed_signals: BTreeSet<String> = report
        .findings
        .iter()
        .map(|f| f.signal_key.clone())
        .collect();
    for mem in &memories {
        if let Some(sig) = &mem.signal_key {
            allowed_signals.insert(sig.clone());
        }
    }
    let guide = moonframe_providers::editable().and_then(|e| e.guide.as_deref());
    let (instructions, context_json) = build_writer_prompt(report, &memories, guide);
    PreparedWriter {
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
        let candidate = memories
            .iter()
            .find(|m| {
                m.name == existing.memory_name
                    && !matches!(m.kind, MemoryType::Rejected | MemoryType::Done)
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
    let (instructions, context_json) = if is_edit {
        build_proposer_prompt(&candidate, &rejected)
    } else {
        build_suggester_prompt(&candidate, &rejected)
    };

    Ok(PreparedProposer {
        is_edit,
        existing_suggestion,
        candidate,
        instructions,
        context_json,
        settings,
    })
}

pub(super) fn persist_audit(
    bg: &BackgroundExecutor,
    log: &Arc<ActivityLog>,
    audit: AgentRunRecord,
) {
    let log = Arc::clone(log);
    bg.spawn(async move {
        log.upsert_agent_run(audit);
    })
    .detach();
}

pub(super) fn persist_audit_and_sug(
    bg: &BackgroundExecutor,
    log: &Arc<ActivityLog>,
    audit: AgentRunRecord,
    sug: Suggestion,
) {
    let log = Arc::clone(log);
    bg.spawn(async move {
        log.upsert_agent_run(audit);
        log.upsert_suggestion(sug);
    })
    .detach();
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

pub(super) fn data_str<'a>(fields: &'a BTreeMap<String, Data>, key: &str) -> Option<&'a str> {
    match fields.get(key) {
        Some(Data::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn extract_usage_ratio(data: &Data) -> Option<f64> {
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
