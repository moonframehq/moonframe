//! `app:devtools` `{ activity = ... }` handler: executes all SQLite queries,
//! mining passes, and Tailor actions off the main thread and delivers the
//! snapshot strictly back to the trusted devtools mod.
//!
//! Security: mutating actions require `self.activity_user_gesture == true`
//! (a direct user click/key on `devtools-activity`), so no other loaded mod
//! can grant consent or trigger agent runs by messaging `devtools-activity`.

use {
    super::{
        now_ms,
        prep::{
            PreparedProposer, PreparedWriter, prepare_proposer_on_bg, prepare_writer_on_bg,
            run_cross_app_mining,
        },
    },
    crate::app::*,
    moonframe_activity::{
        ActivityLog, Query, Via, format_day,
        memory::{Memory, MemoryStore},
        miners::format_date,
        tailor::{SuggestionStatus, TailorLevel, example_sent_payload},
    },
    moonframe_core::with_fields,
    std::collections::BTreeMap,
};

enum PostHubAction {
    // keep-sorted start
    CancelActiveRuns,
    None,
    StartProposer(Box<PreparedProposer>),
    StartWriter(Box<PreparedWriter>),
    UndoRun(String),
    // keep-sorted end
}

impl MoonframeApp {
    /// Handles `app:devtools` `{ activity = action, data?, reply? }` off the
    /// main thread and delivers the result ONLY to the trusted devtools mod.
    pub(in crate::app) fn activity_request(
        &mut self,
        from: &str,
        action: String,
        data: Data,
        reply: Data,
        cx: &mut Context<Self>,
    ) {
        if action != "snapshot" && !self.activity_user_gesture {
            let fields = BTreeMap::from([
                ("ok".to_owned(), Data::Bool(false)),
                (
                    "error".to_owned(),
                    Data::from("Activity changes require a direct click in Developer tools"),
                ),
            ]);
            self.deliver(from, with_fields(&reply, fields), cx);
            return;
        }
        let Some(log) = self.activity.clone() else {
            let fields = BTreeMap::from([
                ("ok".to_owned(), Data::Bool(false)),
                (
                    "error".to_owned(),
                    Data::from("Activity logging is disabled (running without a user folder)"),
                ),
            ]);
            self.deliver(from, with_fields(&reply, fields), cx);
            return;
        };
        let (
            memory_dir,
            user_memory_dir,
            active_agent,
            active_model,
            usage_ratio,
            consent_epoch,
            persist,
        ) = self.hub.update(cx, |hub, _| {
            // Bump consent epoch and cancel active runs immediately on revoke /
            // level=off so no concurrent background preparation can start an
            // agent with stale consent.
            match action.as_str() {
                "revoke_consent" => hub.cancel_active_tailor_runs(),
                "set_level" if map_str(&data, "level") == Some("off") => {
                    hub.cancel_active_tailor_runs();
                },
                "snapshot" => {},
                _ => hub.bump_tailor_consent_epoch(),
            }
            match &hub.tailor {
                Some(t) => (
                    t.memory_dir.clone(),
                    t.user_memory_dir.clone(),
                    t.active_agent.clone(),
                    t.active_model.clone(),
                    t.usage_ratio,
                    t.consent_epoch,
                    Some(t.persist.clone()),
                ),
                None => (
                    paths::memory_dir(self.folders.profile.as_deref()),
                    paths::user_memory_dir(),
                    "claude".to_owned(),
                    "default".to_owned(),
                    None,
                    0,
                    None,
                ),
            }
        });

        let from = from.to_owned();
        let mutated_state = action != "snapshot";
        let bg = cx.background_executor().clone();
        let log_for_bg = log.clone();
        let mem_dir_for_bg = memory_dir.clone();
        let user_mem_for_bg = user_memory_dir.clone();
        let agent_for_bg = active_agent.clone();
        let model_for_bg = active_model.clone();
        let filter_via = map_str(&data, "via").and_then(Via::parse);

        let work = bg.spawn(async move {
            let store = MemoryStore::new(mem_dir_for_bg.clone());
            let mut note: Option<String> = None;
            let mut err: Option<String> = None;
            let mut post = PostHubAction::None;
            let now = now_ms();
            let today = format_date(now);

            match action.as_str() {
                "snapshot" => {},
                "run_writer" => {
                    let report = log_for_bg.run_miners(&store);
                    let prepared =
                        prepare_writer_on_bg(&log_for_bg, &mem_dir_for_bg, &report, consent_epoch);
                    post = PostHubAction::StartWriter(Box::new(prepared));
                },
                "run_proposer" => match prepare_proposer_on_bg(
                    &log_for_bg,
                    &mem_dir_for_bg,
                    true,
                    None,
                    &agent_for_bg,
                    &model_for_bg,
                    usage_ratio,
                    consent_epoch,
                    now,
                ) {
                    Ok(prepared) => post = PostHubAction::StartProposer(Box::new(prepared)),
                    Err(problem) => err = Some(problem),
                },
                "apply_suggestion" => match map_str(&data, "id") {
                    Some(id) => match prepare_proposer_on_bg(
                        &log_for_bg,
                        &mem_dir_for_bg,
                        true,
                        Some(id),
                        &agent_for_bg,
                        &model_for_bg,
                        usage_ratio,
                        consent_epoch,
                        now,
                    ) {
                        Ok(prepared) => post = PostHubAction::StartProposer(Box::new(prepared)),
                        Err(problem) => err = Some(problem),
                    },
                    None => err = Some("missing suggestion id".to_owned()),
                },
                "pause" => {
                    log_for_bg.set_paused(true);
                    log_for_bg.flush();
                    note = Some("Activity logging paused".to_owned());
                },
                "resume" => {
                    log_for_bg.set_paused(false);
                    log_for_bg.flush();
                    note = Some("Activity logging resumed".to_owned());
                },
                "enable" => {
                    log_for_bg.set_enabled(true);
                    log_for_bg.set_paused(false);
                    log_for_bg.flush();
                    note = Some("Activity logging enabled".to_owned());
                },
                "disable" => {
                    log_for_bg.set_enabled(false);
                    log_for_bg.flush();
                    note = Some("Activity logging turned off".to_owned());
                },
                "forget_today" => {
                    log_for_bg.forget_today();
                    log_for_bg.flush();
                    note = Some("Cleared today's activity".to_owned());
                },
                "forget_day" => {
                    if let Some(day) = map_int(&data, "day") {
                        log_for_bg.forget_day(day);
                        log_for_bg.flush();
                        note = Some(format!("Cleared activity for {}", format_day(day)));
                    }
                },
                "forget_all" => {
                    log_for_bg.forget_all();
                    log_for_bg.flush();
                    note = Some("Cleared all raw activity events".to_owned());
                },
                "mine" => {
                    let report = log_for_bg.run_miners(&store);
                    run_cross_app_mining(&mem_dir_for_bg, &user_mem_for_bg);
                    log_for_bg.flush();
                    note = Some(format!(
                        "Mined {} events -> {} patterns",
                        report.event_count,
                        report.findings.len()
                    ));
                },
                "grant_consent" => {
                    let level = map_str(&data, "level")
                        .and_then(TailorLevel::parse)
                        .unwrap_or(TailorLevel::Suggest);
                    log_for_bg.grant_agent_consent(&agent_for_bg, &model_for_bg, level);
                    log_for_bg.flush();
                    note = Some(format!(
                        "Tailor agent runs enabled for {agent_for_bg} ({model_for_bg})"
                    ));
                },
                "revoke_consent" => {
                    log_for_bg.revoke_agent_consent();
                    log_for_bg.flush();
                    post = PostHubAction::CancelActiveRuns;
                    note = Some("Tailor agent runs turned off; memories stay local".to_owned());
                },
                "set_level" => {
                    if let Some(level) = map_str(&data, "level").and_then(TailorLevel::parse) {
                        if log_for_bg.set_level(level, &agent_for_bg, &model_for_bg) {
                            log_for_bg.flush();
                            if level == TailorLevel::Off {
                                post = PostHubAction::CancelActiveRuns;
                            }
                            note = Some(format!("Tailor level set to {}", level.as_str()));
                        } else {
                            err = Some("Grant agent consent before turning Tailor on".to_owned());
                        }
                    }
                },
                "keep_suggestion" => {
                    if let Some(id) = map_str(&data, "id")
                        && let Some(mut sug) =
                            log_for_bg.suggestions(100).into_iter().find(|s| s.id == id)
                    {
                        if sug.acp_run_id.is_some()
                            && matches!(
                                sug.status,
                                SuggestionStatus::Applied | SuggestionStatus::OfferUndo
                            )
                        {
                            sug.status = SuggestionStatus::Kept;
                            log_for_bg.upsert_suggestion(sug);
                            log_for_bg.flush();
                            note =
                                Some("Kept; Tailor will measure the outcome in 14 days".to_owned());
                        } else {
                            err =
                                Some("Only verified applied changes can be marked Kept".to_owned());
                        }
                    }
                },
                "undo_suggestion" => {
                    if let Some(id) = map_str(&data, "id")
                        && let Some(mut sug) =
                            log_for_bg.suggestions(100).into_iter().find(|s| s.id == id)
                    {
                        if let Some(acp_id) = sug.acp_run_id.clone().filter(|_| {
                            matches!(
                                sug.status,
                                SuggestionStatus::Applied
                                    | SuggestionStatus::Kept
                                    | SuggestionStatus::OfferUndo
                            )
                        }) {
                            let _ = store.mark_rejected_signal(
                                &sug.memory_name,
                                log_for_bg.app_name(),
                                Some(&sug.signal_key),
                                "undone by user",
                                &today,
                            );
                            sug.status = SuggestionStatus::Undone;
                            log_for_bg.upsert_suggestion(sug);
                            log_for_bg.flush();
                            post = PostHubAction::UndoRun(acp_id);
                            note = Some("Undid change and marked memory rejected".to_owned());
                        } else {
                            err = Some(
                                "No applied change is recorded for this suggestion".to_owned(),
                            );
                        }
                    }
                },
                "never_suggestion" => {
                    if let Some(id) = map_str(&data, "id")
                        && let Some(mut sug) =
                            log_for_bg.suggestions(100).into_iter().find(|s| s.id == id)
                    {
                        if let Some(acp_id) = sug.acp_run_id.clone().filter(|_| {
                            matches!(
                                sug.status,
                                SuggestionStatus::Applied
                                    | SuggestionStatus::Kept
                                    | SuggestionStatus::OfferUndo
                            )
                        }) {
                            post = PostHubAction::UndoRun(acp_id);
                        }
                        let _ = store.mark_rejected_signal(
                            &sug.memory_name,
                            log_for_bg.app_name(),
                            Some(&sug.signal_key),
                            "dismissed with Never",
                            &today,
                        );
                        sug.status = SuggestionStatus::Rejected;
                        log_for_bg.upsert_suggestion(sug);
                        log_for_bg.flush();
                        note = Some("Dismissed and recorded as rejected".to_owned());
                    }
                },
                "reject_memory" => {
                    if let Some(name) = map_str(&data, "name") {
                        let _ = store.mark_rejected(
                            name,
                            log_for_bg.app_name(),
                            "rejected in devtools",
                            &today,
                        );
                        note = Some(format!("Marked `{name}` rejected"));
                    }
                },
                "delete_memory" => {
                    if let Some(name) = map_str(&data, "name") {
                        let _ = store.remove(name);
                        note = Some(format!("Deleted memory `{name}`"));
                    }
                },
                other => {
                    err = Some(format!("unknown activity action `{other}`"));
                },
            }

            let snapshot = if matches!(post, PostHubAction::None) {
                Some(build_snapshot_data(
                    &log_for_bg,
                    &store,
                    &MemoryStore::new(user_mem_for_bg),
                    &agent_for_bg,
                    &model_for_bg,
                    usage_ratio,
                    filter_via,
                    note.clone(),
                    err.clone(),
                ))
            } else {
                None
            };
            (post, note, err, snapshot)
        });

        cx.spawn(async move |this, cx| {
            let (post, mut note, mut err, ready_snapshot) = work.await;
            if let Some(fields) = ready_snapshot {
                let _ = this.update(cx, |app, cx| {
                    if mutated_state {
                        app.hub.update(cx, |hub, _| hub.bump_tailor_consent_epoch());
                    }
                    app.deliver(&from, with_fields(&reply, fields), cx);
                });
                return;
            }
            let _ = this.update(cx, |app, cx| {
                app.hub.update(cx, |hub, _| match post {
                    PostHubAction::None => {},
                    PostHubAction::StartWriter(prepared) => {
                        match hub.start_prepared_writer(*prepared) {
                            Ok(id) => note = Some(format!("Started memory writer ({id})")),
                            Err(problem) => err = Some(problem),
                        }
                    },
                    PostHubAction::StartProposer(prepared) => {
                        let verb = if prepared.is_edit {
                            "Started applying change"
                        } else {
                            "Started drafting suggestion"
                        };
                        match hub.start_prepared_proposer(*prepared) {
                            Ok(id) => note = Some(format!("{verb} ({id})")),
                            Err(problem) => err = Some(problem),
                        }
                    },
                    PostHubAction::CancelActiveRuns => hub.cancel_active_tailor_runs(),
                    PostHubAction::UndoRun(acp_id) => {
                        hub.bump_tailor_consent_epoch();
                        hub.undo_tailor_run(&acp_id);
                    },
                });
            });
            if let Some(persist) = persist {
                let _ = persist.flush().await;
            }
            let fields = cx
                .background_executor()
                .spawn(async move {
                    log.flush();
                    build_snapshot_data(
                        &log,
                        &MemoryStore::new(memory_dir),
                        &MemoryStore::new(user_memory_dir),
                        &active_agent,
                        &active_model,
                        usage_ratio,
                        filter_via,
                        note,
                        err,
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.deliver(&from, with_fields(&reply, fields), cx);
            });
        })
        .detach();
    }
}

#[allow(clippy::too_many_arguments)]
fn build_snapshot_data(
    log: &ActivityLog,
    store: &MemoryStore,
    user_store: &MemoryStore,
    active_agent: &str,
    active_model: &str,
    usage_ratio: Option<f64>,
    filter_via: Option<Via>,
    note: Option<String>,
    error: Option<String>,
) -> BTreeMap<String, Data> {
    let events = log.recent(&Query {
        app: Some(log.app_name().to_owned()),
        via: filter_via,
        limit: 120,
        ..Query::default()
    });
    let stats = log.stats();
    let settings = log.settings();
    let memories = store.list();
    let user_memories = user_store.list();
    let suggestions = log.suggestions(30);
    let agent_runs = log.agent_runs(20);

    let event_list = events
        .into_iter()
        .map(|e| {
            let mut m = BTreeMap::from([
                ("id".to_owned(), Data::Integer(e.id)),
                ("time_ms".to_owned(), Data::Integer(e.time_ms)),
                ("module".to_owned(), Data::from(e.module)),
                ("via".to_owned(), Data::from(e.via.as_str())),
                ("msg".to_owned(), Data::from(e.msg_name)),
                ("count".to_owned(), Data::Integer(i64::from(e.count))),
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
        })
        .collect();

    let day_list = stats
        .days
        .into_iter()
        .map(|d| {
            Data::Map(BTreeMap::from([
                ("day".to_owned(), Data::Integer(d.day)),
                ("label".to_owned(), Data::from(format_day(d.day))),
                ("count".to_owned(), Data::Integer(d.count as i64)),
            ]))
        })
        .collect();

    let mem_to_data = |m: Memory| {
        let mut map = BTreeMap::from([
            ("name".to_owned(), Data::from(m.name)),
            ("description".to_owned(), Data::from(m.description)),
            ("type".to_owned(), Data::from(m.kind.as_str())),
            ("app".to_owned(), Data::from(m.app)),
            ("confidence".to_owned(), Data::Number(m.confidence)),
            ("seen".to_owned(), Data::Integer(m.evidence.seen as i64)),
            ("of".to_owned(), Data::Integer(m.evidence.of as i64)),
            ("since".to_owned(), Data::from(m.evidence.since)),
            ("body".to_owned(), Data::from(m.body)),
        ]);
        if let Some(suggest) = m.suggest {
            map.insert("suggest".to_owned(), Data::from(suggest));
        }
        if let Some(size) = m.size {
            map.insert("size".to_owned(), Data::from(size));
        }
        Data::Map(map)
    };

    let sug_list = suggestions
        .into_iter()
        .map(|s| {
            let mut map = BTreeMap::from([
                ("id".to_owned(), Data::from(s.id)),
                ("memory".to_owned(), Data::from(s.memory_name)),
                ("title".to_owned(), Data::from(s.title)),
                ("observed".to_owned(), Data::from(s.observed)),
                ("change".to_owned(), Data::from(s.change_summary)),
                ("size".to_owned(), Data::from(s.size.as_str())),
                ("status".to_owned(), Data::from(s.status.as_str())),
                ("created_at".to_owned(), Data::Integer(s.created_at)),
            ]);
            if let Some(run_id) = s.acp_run_id {
                map.insert("acp_run_id".to_owned(), Data::from(run_id));
            }
            if let Some(outcome) = s.outcome {
                map.insert("outcome".to_owned(), Data::from(outcome));
            }
            Data::Map(map)
        })
        .collect();

    let run_list = agent_runs
        .into_iter()
        .map(|r| {
            let mut map = BTreeMap::from([
                ("id".to_owned(), Data::from(r.id)),
                ("kind".to_owned(), Data::from(r.kind.as_str())),
                ("agent".to_owned(), Data::from(r.agent)),
                ("model".to_owned(), Data::from(r.model)),
                ("started_at".to_owned(), Data::Integer(r.started_at)),
                ("status".to_owned(), Data::from(r.status)),
                ("exact_input".to_owned(), Data::from(r.exact_input)),
            ]);
            if let Some(summary) = r.summary {
                map.insert("summary".to_owned(), Data::from(summary));
            }
            Data::Map(map)
        })
        .collect();

    let mut settings_map = BTreeMap::from([
        (
            "logging_enabled".to_owned(),
            Data::Bool(settings.logging_enabled),
        ),
        (
            "logging_needs_ask".to_owned(),
            Data::Bool(settings.logging_needs_ask),
        ),
        (
            "logging_paused".to_owned(),
            Data::Bool(settings.logging_paused),
        ),
        ("level".to_owned(), Data::from(settings.level.as_str())),
        (
            "agent_authorized".to_owned(),
            Data::Bool(settings.agent_authorized(active_agent, active_model)),
        ),
        (
            "consent_stale".to_owned(),
            Data::Bool(settings.consent_stale(active_agent, active_model)),
        ),
    ]);
    if let Some(consent) = settings.consent {
        settings_map.insert("consent_agent".to_owned(), Data::from(consent.agent));
        settings_map.insert("consent_model".to_owned(), Data::from(consent.model));
    }

    let mut fields = BTreeMap::from([
        ("ok".to_owned(), Data::Bool(error.is_none())),
        ("app".to_owned(), Data::from(log.app_name())),
        ("writable".to_owned(), Data::Bool(log.writable())),
        ("active_agent".to_owned(), Data::from(active_agent)),
        ("active_model".to_owned(), Data::from(active_model)),
        (
            "example_input".to_owned(),
            Data::from(example_sent_payload(log.app_name())),
        ),
        ("events".to_owned(), Data::List(event_list)),
        ("days".to_owned(), Data::List(day_list)),
        (
            "total_events".to_owned(),
            Data::Integer(stats.total_events as i64),
        ),
        (
            "slow_events".to_owned(),
            Data::Integer(stats.slow_events as i64),
        ),
        (
            "dropped_events".to_owned(),
            Data::Integer(stats.dropped_events as i64),
        ),
        ("settings".to_owned(), Data::Map(settings_map)),
        (
            "memories".to_owned(),
            Data::List(memories.into_iter().map(mem_to_data).collect()),
        ),
        (
            "user_memories".to_owned(),
            Data::List(user_memories.into_iter().map(mem_to_data).collect()),
        ),
        ("suggestions".to_owned(), Data::List(sug_list)),
        ("agent_runs".to_owned(), Data::List(run_list)),
    ]);
    if let Some(ratio) = usage_ratio {
        fields.insert("usage_ratio".to_owned(), Data::Number(ratio));
    }
    if let Some(note) = note {
        fields.insert("status".to_owned(), Data::from(note));
    }
    if let Some(error) = error {
        fields.insert("error".to_owned(), Data::from(error));
    }
    fields
}

fn map_str<'a>(data: &'a Data, key: &str) -> Option<&'a str> {
    let Data::Map(fields) = data else {
        return None;
    };
    match fields.get(key) {
        Some(Data::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn map_int(data: &Data, key: &str) -> Option<i64> {
    let Data::Map(fields) = data else {
        return None;
    };
    match fields.get(key) {
        Some(Data::Integer(n)) => Some(*n),
        Some(Data::Number(n)) if n.is_finite() => Some(*n as i64),
        _ => None,
    }
}
