//! Hub-owned Tailor orchestration: idle mining, cross-app memory promotion,
//! and consent-gated daily writer/proposer runs over `provider:acp`.

use {
    super::{TAILOR_PROPOSER, TAILOR_WRITER, now_ms},
    crate::app::*,
    moonframe_activity::{
        ActivityLog, Event, Via,
        memory::{Memory, MemoryStore, MemoryType, mine_cross_app},
        miners::{FindingSize, MinedReport, format_date},
        tailor::{
            AgentRunKind, AgentRunRecord, GuardrailCheck, MAX_USAGE_RATIO, MIN_PROPOSE_CONFIDENCE,
            Suggestion, SuggestionSize, SuggestionStatus, TailorLevel, build_proposer_prompt,
            build_writer_prompt, can_run_proposer, can_run_writer, parse_writer_output,
            pick_candidate, setting_suggestion_from_finding,
        },
    },
    std::{collections::BTreeMap, path::Path, time::Duration},
};

/// Wait this long without user input before running idle miners (section 2.1).
const IDLE_MINE_DELAY: Duration = Duration::from_secs(60);
/// Minimum interval between automatic idle miner passes (1 hour).
const MINE_COOLDOWN_MS: i64 = 3_600_000;

/// Shared Tailor state owned by [`Hub`].
pub(in crate::app) struct TailorHub {
    pub(in crate::app) log: Arc<ActivityLog>,
    pub(in crate::app) memory_dir: PathBuf,
    pub(in crate::app) user_memory_dir: PathBuf,
    pub(in crate::app) app_name: String,
    pub(in crate::app) active_agent: String,
    pub(in crate::app) active_model: String,
    pub(in crate::app) usage_ratio: Option<f64>,
    idle_seq: u64,
    pending_writer: Option<String>,
    pending_proposer: Option<(String, String)>,
    next_seq: u64,
}

impl TailorHub {
    /// Opens the profile's activity database when persistent state is enabled.
    pub(in crate::app) fn open(folders: &Folders) -> Option<Self> {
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
            memory_dir: paths::memory_dir(profile),
            user_memory_dir: paths::user_memory_dir(),
            app_name,
            active_agent: "claude".to_owned(),
            active_model: "default".to_owned(),
            usage_ratio: None,
            idle_seq: 0,
            pending_writer: None,
            pending_proposer: None,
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

    /// Tracks active agent/model from `app.acp` and plan headroom from
    /// `app.usage` for consent validation (1.5) and usage guardrails (3.4).
    pub(in crate::app) fn observe_published(&mut self, provider: &str, data: &Data) {
        if provider == "acp" {
            let Data::Map(fields) = data else {
                return;
            };
            if let Some(Data::String(agent)) = fields.get("default")
                && !agent.is_empty()
            {
                self.active_agent = agent.clone();
            }
            if let Some(Data::List(runs)) = fields.get("runs")
                && let Some(Data::Map(latest)) = runs.first()
                && let Some(Data::String(model)) = latest.get("model")
                && !model.is_empty()
            {
                self.active_model = model.clone();
            }
        } else if provider == "usage" {
            self.usage_ratio = extract_usage_ratio(data);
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

    /// Handles `provider:acp` replies. Returns `true` when the reply belonged
    /// to a host-internal Tailor run (so it is never delivered to Luau mods).
    pub(in crate::app) fn handle_acp_reply(&mut self, to: &str, msg: &Data) -> bool {
        let Data::Map(fields) = msg else {
            return matches!(to, TAILOR_WRITER | TAILOR_PROPOSER);
        };
        let action = fields
            .get("action")
            .and_then(|v| match v {
                Data::String(s) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or("");
        let run_id = fields.get("run").and_then(|v| match v {
            Data::String(s) => Some(s.clone()),
            _ => None,
        });

        if to == moonframe_core::FEEDBACK && action == "finished" {
            let status = fields
                .get("status")
                .and_then(|v| match v {
                    Data::String(s) => Some(s.as_str()),
                    _ => None,
                })
                .unwrap_or("done");
            let mut ev = Event::new(&self.app_name, "feedback", Via::System, "acp:finished");
            ev.instance = run_id;
            ev.msg_fields = vec![status.to_owned()];
            self.log.record(ev);
            return false;
        }

        if to == TAILOR_WRITER {
            self.finish_writer_reply(action, run_id, fields);
            return true;
        }
        if to == TAILOR_PROPOSER {
            self.finish_proposer_reply(action, run_id, fields);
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
        let Some(audit_id) = self.pending_writer.clone() else {
            return;
        };
        if action == "start" {
            if let Some(mut run) = self
                .log
                .agent_runs(20)
                .into_iter()
                .find(|r| r.id == audit_id)
            {
                run.acp_run_id = acp_run_id;
                run.status = "running".to_owned();
                self.log.upsert_agent_run(run);
            }
            return;
        }
        if action != "finished" {
            return;
        }
        self.pending_writer = None;
        let ok = matches!(fields.get("ok"), Some(Data::Bool(true)));
        let message = fields
            .get("message")
            .or_else(|| fields.get("error"))
            .and_then(|v| match v {
                Data::String(s) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or("");
        let now = now_ms();
        let today = format_date(now);
        let mut summary = String::new();
        if ok && let Some(output) = parse_writer_output(message) {
            let store = MemoryStore::new(self.memory_dir.clone());
            let mut written = 0usize;
            for draft in output.upsert {
                if let Some(existing) = store.get(&draft.name)
                    && matches!(existing.kind, MemoryType::Rejected | MemoryType::Done)
                {
                    continue;
                }
                if let Some(mem) = draft.into_memory(&self.app_name, &today)
                    && store.save(&mem).is_ok()
                {
                    written += 1;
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
            self.log.save_setting("last_writer_at", &now.to_string());
        } else if !message.is_empty() {
            summary = message.chars().take(200).collect();
        }
        if let Some(mut run) = self
            .log
            .agent_runs(20)
            .into_iter()
            .find(|r| r.id == audit_id)
        {
            run.acp_run_id = acp_run_id.or(run.acp_run_id);
            run.finished_at = Some(now);
            run.status = if ok {
                "done"
            } else {
                "failed"
            }
            .to_owned();
            run.summary = (!summary.is_empty()).then_some(summary);
            self.log.upsert_agent_run(run);
        }
    }

    fn finish_proposer_reply(
        &mut self,
        action: &str,
        acp_run_id: Option<String>,
        fields: &BTreeMap<String, Data>,
    ) {
        let Some((audit_id, sug_id)) = self.pending_proposer.clone() else {
            return;
        };
        if action == "start" {
            if let Some(mut run) = self
                .log
                .agent_runs(20)
                .into_iter()
                .find(|r| r.id == audit_id)
            {
                run.acp_run_id = acp_run_id.clone();
                run.status = "running".to_owned();
                self.log.upsert_agent_run(run);
            }
            if let Some(mut sug) = self
                .log
                .suggestions(50)
                .into_iter()
                .find(|s| s.id == sug_id)
            {
                sug.acp_run_id = acp_run_id;
                self.log.upsert_suggestion(sug);
            }
            return;
        }
        if action != "finished" {
            return;
        }
        self.pending_proposer = None;
        let ok = matches!(fields.get("ok"), Some(Data::Bool(true)));
        let status = fields
            .get("status")
            .and_then(|v| match v {
                Data::String(s) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or("failed");
        let message = fields
            .get("message")
            .or_else(|| fields.get("error"))
            .and_then(|v| match v {
                Data::String(s) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or("");
        let now = now_ms();
        let succeeded = ok && status == "done";

        if let Some(mut run) = self
            .log
            .agent_runs(20)
            .into_iter()
            .find(|r| r.id == audit_id)
        {
            run.acp_run_id = acp_run_id.clone().or(run.acp_run_id);
            run.finished_at = Some(now);
            run.status = status.to_owned();
            run.summary = (!message.is_empty()).then(|| message.chars().take(240).collect());
            self.log.upsert_agent_run(run);
        }

        if let Some(mut sug) = self
            .log
            .suggestions(50)
            .into_iter()
            .find(|s| s.id == sug_id)
        {
            sug.acp_run_id = acp_run_id.or(sug.acp_run_id);
            if succeeded {
                let settings = self.log.settings();
                sug.status = if settings.level == TailorLevel::ApplySmall
                    && matches!(sug.size, SuggestionSize::Small | SuggestionSize::Setting)
                {
                    SuggestionStatus::Applied
                } else {
                    SuggestionStatus::Pending
                };
                if !message.is_empty() {
                    sug.change_summary = message.chars().take(280).collect();
                }
                self.log.save_setting("last_proposer_at", &now.to_string());
            } else {
                sug.status = SuggestionStatus::Dropped;
                sug.outcome = Some(format!("dropped: {status}"));
            }
            self.log.upsert_suggestion(sug);
        }
    }

    fn next_id(&mut self, prefix: &str) -> String {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        format!("{prefix}-{}-{seq}", now_ms())
    }
}

impl Hub {
    /// Schedules one debounced 60 s idle mining pass after user input.
    /// An idle window runs zero timers and draws zero frames.
    pub(in crate::app) fn note_activity(&mut self, cx: &mut Context<Self>) {
        let Some(tailor) = self.tailor.as_mut() else {
            return;
        };
        if !tailor.log.is_recording() {
            return;
        }
        tailor.idle_seq = tailor.idle_seq.wrapping_add(1);
        let seq = tailor.idle_seq;
        let log = tailor.log.clone();
        let memory_dir = tailor.memory_dir.clone();
        let user_memory_dir = tailor.user_memory_dir.clone();

        cx.spawn(async move |hub, cx| {
            cx.background_executor().timer(IDLE_MINE_DELAY).await;
            let should_mine = hub
                .read_with(cx, |hub, _| {
                    let Some(tailor) = &hub.tailor else {
                        return false;
                    };
                    if tailor.idle_seq != seq {
                        return false;
                    }
                    let now = now_ms();
                    tailor
                        .log
                        .settings()
                        .last_mined_at
                        .is_none_or(|last| now.saturating_sub(last) >= MINE_COOLDOWN_MS)
                })
                .unwrap_or(false);
            if !should_mine {
                return;
            }
            let report = cx
                .background_executor()
                .spawn(async move {
                    let store = MemoryStore::new(memory_dir.clone());
                    let report = log.run_miners(&store);
                    run_cross_app_mining(&memory_dir, &user_memory_dir);
                    report
                })
                .await;
            let _ = hub.update(cx, |hub, _| {
                hub.maybe_run_tailor_after_mine(&report);
            });
        })
        .detach();
    }

    fn maybe_run_tailor_after_mine(&mut self, report: &MinedReport) {
        let Some(tailor) = self.tailor.as_mut() else {
            return;
        };
        let now = now_ms();
        let existing_suggestions = tailor.log.suggestions(50);
        // Setting-size findings come from miners alone and need no agent run (3.1).
        for finding in &report.findings {
            if finding.size == FindingSize::Setting
                && finding.confidence >= MIN_PROPOSE_CONFIDENCE
                && !existing_suggestions
                    .iter()
                    .any(|s| s.memory_name == finding.name)
            {
                let id = tailor.next_id("setting");
                tailor
                    .log
                    .upsert_suggestion(setting_suggestion_from_finding(
                        &tailor.app_name,
                        finding,
                        id,
                        now,
                    ));
            }
        }
        let settings = tailor.log.settings();
        if tailor.pending_writer.is_none()
            && can_run_writer(
                &settings,
                &tailor.active_agent,
                &tailor.active_model,
                tailor.usage_ratio,
                !report.findings.is_empty(),
                now,
            ) == GuardrailCheck::Allowed
        {
            let _ = self.start_tailor_writer(report);
        } else if tailor.pending_proposer.is_none() {
            let _ = self.start_tailor_proposer(false);
        }
    }

    /// Starts a consent-checked read-only Tailor writer run over `provider:acp`.
    pub(in crate::app) fn start_tailor_writer(
        &mut self,
        report: &MinedReport,
    ) -> Result<String, String> {
        let Some(tailor) = self.tailor.as_mut() else {
            return Err("activity log is not active".to_owned());
        };
        if tailor.pending_writer.is_some() {
            return Err("a writer run is already in progress".to_owned());
        }
        let settings = tailor.log.settings();
        if !settings.agent_authorized(&tailor.active_agent, &tailor.active_model) {
            return Err("grant agent consent for the current agent and model first".to_owned());
        }
        if let Some(ratio) = tailor.usage_ratio
            && ratio >= MAX_USAGE_RATIO
        {
            return Err("stopped: plan usage limit is near".to_owned());
        }
        let store = MemoryStore::new(tailor.memory_dir.clone());
        let memories = store.list();
        let guide = moonframe_providers::editable().and_then(|e| e.guide.as_deref());
        let (instructions, exact_input) = build_writer_prompt(report, &memories, guide);
        let audit_id = tailor.next_id("writer");
        let now = now_ms();
        let agent = tailor.active_agent.clone();
        let model = tailor.active_model.clone();

        // Persist the exact input BEFORE sending to the agent (section 1.5).
        tailor.log.upsert_agent_run(AgentRunRecord {
            id: audit_id.clone(),
            kind: AgentRunKind::Writer,
            app: tailor.app_name.clone(),
            agent: agent.clone(),
            model,
            started_at: now,
            finished_at: None,
            status: "starting".to_owned(),
            exact_input: exact_input.clone(),
            summary: None,
            acp_run_id: None,
        });
        tailor.pending_writer = Some(audit_id.clone());

        let msg = Data::Map(BTreeMap::from([
            (
                "start".to_owned(),
                Data::from("Distil these usage aggregates into Tailor memory updates."),
            ),
            ("id".to_owned(), Data::from(audit_id.as_str())),
            ("agent".to_owned(), Data::from(agent)),
            ("instructions".to_owned(), Data::from(instructions)),
            (
                "context".to_owned(),
                Data::Map(BTreeMap::from([(
                    "tailor_aggregates".to_owned(),
                    Data::from(exact_input),
                )])),
            ),
        ]));
        self.send_provider("acp", TAILOR_WRITER, msg)?;
        Ok(audit_id)
    }

    /// Starts a consent-checked Tailor proposer run over `provider:acp`.
    pub(in crate::app) fn start_tailor_proposer(&mut self, manual: bool) -> Result<String, String> {
        let Some(tailor) = self.tailor.as_mut() else {
            return Err("activity log is not active".to_owned());
        };
        if tailor.pending_proposer.is_some() {
            return Err("a proposer run is already in progress".to_owned());
        }
        let settings = tailor.log.settings();
        let store = MemoryStore::new(tailor.memory_dir.clone());
        let memories = store.list();
        let suggestions = tailor.log.suggestions(50);
        let candidate = pick_candidate(&memories, &suggestions)
            .cloned()
            .ok_or_else(|| "no eligible high-confidence memory to propose".to_owned())?;
        let now = now_ms();
        if manual {
            if !settings.agent_authorized(&tailor.active_agent, &tailor.active_model) {
                return Err("grant agent consent for the current agent and model first".to_owned());
            }
            if let Some(ratio) = tailor.usage_ratio
                && ratio >= MAX_USAGE_RATIO
            {
                return Err("stopped: plan usage limit is near".to_owned());
            }
        } else if let GuardrailCheck::Blocked(reason) = can_run_proposer(
            &settings,
            &tailor.active_agent,
            &tailor.active_model,
            tailor.usage_ratio,
            Some(&candidate),
            now,
        ) {
            return Err(reason.to_owned());
        }

        let rejected: Vec<Memory> = memories
            .into_iter()
            .filter(|m| m.kind == MemoryType::Rejected)
            .collect();
        let (instructions, exact_input) = build_proposer_prompt(&candidate, &rejected);
        let audit_id = tailor.next_id("proposer");
        let sug_id = tailor.next_id("sug");
        let agent = tailor.active_agent.clone();
        let model = tailor.active_model.clone();

        tailor.log.upsert_agent_run(AgentRunRecord {
            id: audit_id.clone(),
            kind: AgentRunKind::Proposer,
            app: tailor.app_name.clone(),
            agent: agent.clone(),
            model,
            started_at: now,
            finished_at: None,
            status: "starting".to_owned(),
            exact_input: exact_input.clone(),
            summary: Some(candidate.name.clone()),
            acp_run_id: None,
        });
        let size = candidate
            .size
            .as_deref()
            .and_then(SuggestionSize::parse)
            .unwrap_or(SuggestionSize::Small);
        tailor.log.upsert_suggestion(Suggestion {
            id: sug_id.clone(),
            memory_name: candidate.name.clone(),
            app: tailor.app_name.clone(),
            title: candidate
                .suggest
                .clone()
                .unwrap_or_else(|| candidate.description.clone()),
            observed: candidate.description.clone(),
            change_summary: "Preparing change with your agent…".to_owned(),
            size,
            signal_key: candidate
                .signal_key
                .clone()
                .unwrap_or_else(|| candidate.name.clone()),
            baseline_rate: candidate.confidence,
            acp_run_id: None,
            before_shot: None,
            after_shot: None,
            status: SuggestionStatus::Pending,
            created_at: now,
            measured_at: None,
            outcome: None,
        });
        tailor.pending_proposer = Some((audit_id.clone(), sug_id.clone()));

        let prompt = format!(
            "Implement this Tailor improvement: {}",
            candidate
                .suggest
                .as_deref()
                .unwrap_or(&candidate.description)
        );
        let msg = Data::Map(BTreeMap::from([
            ("start".to_owned(), Data::from(prompt)),
            ("id".to_owned(), Data::from(audit_id.as_str())),
            ("agent".to_owned(), Data::from(agent)),
            ("app".to_owned(), Data::Bool(true)),
            ("instructions".to_owned(), Data::from(instructions)),
            (
                "context".to_owned(),
                Data::Map(BTreeMap::from([(
                    "tailor_memory".to_owned(),
                    Data::from(exact_input),
                )])),
            ),
        ]));
        self.send_provider("acp", TAILOR_PROPOSER, msg)?;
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

fn extract_usage_ratio(data: &Data) -> Option<f64> {
    let Data::Map(fields) = data else {
        return None;
    };
    let Data::List(providers) = fields.get("providers")? else {
        return None;
    };
    let mut max_ratio: Option<f64> = None;
    for provider in providers {
        let Data::Map(item) = provider else {
            continue;
        };
        for key in ["percent", "used_percent", "ratio"] {
            let val = match item.get(key) {
                Some(Data::Number(n)) if n.is_finite() => Some(*n),
                Some(Data::Integer(n)) => Some(*n as f64),
                _ => None,
            };
            if let Some(v) = val {
                let ratio = if v > 1.0 {
                    v / 100.0
                } else {
                    v
                };
                let clamped = ratio.clamp(0.0, 1.0);
                max_ratio = Some(max_ratio.map_or(clamped, |m| m.max(clamped)));
            }
        }
    }
    max_ratio
}
