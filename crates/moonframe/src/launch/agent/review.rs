//! Host-side proposal preparation, off-thread replay, `confirm.luau` shell
//! verification, and trusted review decisions (reject / conflict / stale / approve).

#[path = "inspector.rs"]
pub(super) mod inspector;

use {
    super::{
        discover::{
            ActiveLayoutReview, ActiveReview, ActiveThresholdReview, Discovery, HostState,
            SourceMap, discover, extract_width_constant, grant_for, layout_copy, layout_offer_for,
            mounted_owners, threshold_choices, threshold_copy,
        },
        session::{SharedBridge, error_json},
    },
    moonframe_core::{CaptureGrant, SemanticAction, Workspace},
    moonframe_providers::{
        to_json,
        window_agent::{
            proposal::{
                layout::{LayoutJob, LayoutPick, LayoutSession},
                threshold::{ThresholdGrant, ThresholdMode},
            },
            review::{
                LayoutReviewAdapter, ReviewController, ReviewError, ReviewStage, ReviewSummary,
                ThresholdReviewAdapter, ThresholdReviewJob,
            },
        },
    },
    serde_json::{Value, json},
    std::{fs, path::Path, sync::Arc},
};

enum PreparedProposal {
    Reply(Value),
    Layout(u64, LayoutJob, Value),
    Threshold(u64, ThresholdReviewJob, Value),
    Weight(Box<inspector::Work>),
}

impl SharedBridge {
    pub(super) fn handle_proposal(&self, input: &Value, is_undo: bool) -> Value {
        let sources = if is_undo || input["change"] == "semibold" {
            SourceMap::new()
        } else {
            self.preload_sources()
        };
        let req = input.clone();
        let Ok(prepared) =
            self.call_ws(move |ws, state| Ok(prepare_proposal(ws, state, &req, is_undo, &sources)))
        else {
            return error_json("unavailable");
        };
        match prepared {
            PreparedProposal::Reply(v) => v,
            PreparedProposal::Weight(work) => work.run(self),
            PreparedProposal::Layout(token, job, ack) => {
                // Run inert replay strictly OFF the UI thread.
                let checked = job.run_inert(|_, _, _| Ok(()));
                self.call_ws(move |ws, state| {
                    let Some(ActiveReview::Layout(r)) = &mut state.active else {
                        return Ok(error_json("stale"));
                    };
                    if r.review_token != token {
                        return Ok(error_json("stale"));
                    }
                    let Ok(checked) = checked else {
                        state.archive_active("denied");
                        return Ok(error_json("unsupported"));
                    };
                    match r.controller.finish(ws, checked) {
                        Ok((summary, _)) => {
                            r.summary = Some(summary.clone());
                            state.proposal_count += 1;
                            Ok(ack)
                        },
                        Err(err) => {
                            state.archive_active("denied");
                            Ok(error_json(if err == ReviewError::Stale {
                                "stale"
                            } else {
                                "denied"
                            }))
                        },
                    }
                })
                .unwrap_or_else(|_| error_json("unavailable"))
            },
            PreparedProposal::Threshold(token, job, ack) => {
                let checked = job.run();
                self.call_ws(move |ws, state| {
                    let Some(ActiveReview::Threshold(r)) = &mut state.active else {
                        return Ok(error_json("stale"));
                    };
                    if r.review_token != token {
                        return Ok(error_json("stale"));
                    }
                    let Ok(checked) = checked else {
                        state.archive_active("denied");
                        return Ok(error_json("unsupported"));
                    };
                    match r.controller.finish(ws, checked) {
                        Ok((summary, _)) => {
                            r.summary = Some(summary.clone());
                            state.proposal_count += 1;
                            Ok(ack)
                        },
                        Err(err) => {
                            state.archive_active("denied");
                            Ok(error_json(if err == ReviewError::Stale {
                                "stale"
                            } else {
                                "denied"
                            }))
                        },
                    }
                })
                .unwrap_or_else(|_| error_json("unavailable"))
            },
        }
    }

    /// Trusted host-side review decision channel (NEVER exposed on `--agent` wire).
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn handle_review_command(&self, cmd: &Value) -> Value {
        match cmd["review"].as_str() {
            Some("properties" | "preview_property") => inspector::properties::command(self, cmd),
            Some("grant_label_weight") => inspector::grant(self, cmd),
            Some("summary") => self
                .call_ws(|ws, state| {
                    inspector::refresh(ws, state);
                    let found = match &state.active {
                        Some(ActiveReview::Weight(r)) => r.summary(),
                        Some(ActiveReview::Layout(r)) => {
                            r.summary.as_ref().map(|s| (r.review_token, s))
                        },
                        Some(ActiveReview::Threshold(r)) => {
                            r.summary.as_ref().map(|s| (r.review_token, s))
                        },
                        None => None,
                    };
                    Ok(match found {
                        Some((token, s)) => json!({
                            "ok": true, "pending": true, "token": token,
                            "summary": to_json(&s.to_data()),
                        }),
                        None => json!({"ok": true, "pending": false}),
                    })
                })
                .unwrap_or_else(|e| json!({"ok": false, "error": e})),
            Some("reject") => {
                let token = cmd["token"].as_u64();
                self.call_ws(move |_, state| match &mut state.active {
                    Some(ActiveReview::Weight(r)) => Ok(r.reject(token)),
                    Some(ActiveReview::Layout(r))
                        if r.controller.stage() != ReviewStage::Previewing
                            || token.is_some_and(|t| t != r.review_token) =>
                    {
                        Ok(json!({"ok":false,"error":"stale"}))
                    },
                    Some(ActiveReview::Threshold(r))
                        if r.controller.stage() != ReviewStage::Previewing
                            || token.is_some_and(|t| t != r.review_token) =>
                    {
                        Ok(json!({"ok":false,"error":"stale"}))
                    },
                    Some(ActiveReview::Layout(r)) => {
                        r.controller.reject();
                        r.summary = None;
                        if let Some(inv) = r.undo_backup.take() {
                            state.layout_inverse = Some(inv);
                        }
                        Ok(json!({"ok": true, "state": "denied"}))
                    },
                    Some(ActiveReview::Threshold(r)) => {
                        r.controller.reject();
                        r.summary = None;
                        r.state = "denied";
                        if let Some(inv) = r.undo_backup.take() {
                            state.threshold_inverse = Some(inv);
                        }
                        Ok(json!({"ok": true, "state": "denied"}))
                    },
                    None => Ok(json!({"ok": false, "error": "no pending review"})),
                })
                .unwrap_or_else(|e| json!({"ok": false, "error": e}))
            },
            Some("approve") => {
                self.approve_pending(cmd["simulate_conflict"] == true, cmd["token"].as_u64())
            },
            Some("check_confirm_shell") => {
                let info = self.call_ws(|ws, state| {
                    inspector::refresh(ws, state);
                    let summary = match &state.active {
                        Some(ActiveReview::Weight(r)) => r.summary().map(|(_, s)| s.clone()),
                        Some(ActiveReview::Layout(r)) => r.summary.clone(),
                        Some(ActiveReview::Threshold(r)) => r.summary.clone(),
                        None => None,
                    };
                    let Some(summary) = summary else {
                        return Ok(Err("no pending review".to_owned()));
                    };
                    let confirm = ws
                        .components()
                        .iter()
                        .find(|c| c.name == "confirm")
                        .map(|c| c.path.clone());
                    let dialog = ws
                        .components()
                        .iter()
                        .find(|c| c.name == "dialog")
                        .map(|c| c.path.clone());
                    match (confirm, dialog) {
                        (Some(c), Some(d)) => Ok(Ok((summary, c, d))),
                        (None, _) => Ok(Err("missing confirm".to_owned())),
                        (_, None) => Ok(Err("missing dialog".to_owned())),
                    }
                });
                match info {
                    Ok(Ok((summary, confirm_path, dialog_path))) => {
                        verify_confirm_shell(&confirm_path, &dialog_path, &summary)
                    },
                    Ok(Err(err)) => json!({"ok": false, "error": err}),
                    Err(e) => json!({"ok": false, "error": e}),
                }
            },
            Some("check_state") => {
                let (Some(owner), Some(field)) = (
                    cmd["owner"].as_str().map(str::to_owned),
                    cmd["field"].as_str().map(str::to_owned),
                ) else {
                    return json!({"ok": false, "error": "missing owner or field"});
                };
                self.call_ws(move |ws, _| {
                    let value = ws
                        .slot(&owner)
                        .and_then(|s| s.state_field(&field))
                        .map(|d| to_json(&d));
                    Ok(json!({"ok": true, "value": value}))
                })
                .unwrap_or_else(|e| json!({"ok": false, "error": e}))
            },
            _ => json!({"ok": false, "error": "unknown review command"}),
        }
    }

    // Drop the consumed controller and return its saved inverse atomically.
    // Only a definitive failure of this approval may release the reservation.
    fn publication_failed(&self, expected_token: u64) {
        let _ = self.call_ws(move |_, state| {
            let matches = match &state.active {
                Some(ActiveReview::Weight(r)) => r.token == expected_token && r.approved(),
                Some(ActiveReview::Layout(r)) => {
                    r.review_token == expected_token
                        && r.controller.stage() == ReviewStage::Approved
                },
                Some(ActiveReview::Threshold(r)) => {
                    r.review_token == expected_token
                        && r.controller.stage() == ReviewStage::Approved
                },
                None => false,
            };
            if matches {
                state.archive_active("denied");
            }
            Ok(())
        });
    }

    fn approve_pending(&self, simulate_conflict: bool, requested_token: Option<u64>) -> Value {
        // Step 1: Capture the exact active review token and path on the window thread.
        let (expected_token, path, label) = match self.call_ws(move |_, state| {
            Ok(match &state.active {
                Some(ActiveReview::Weight(r)) => {
                    if requested_token != Some(r.token) || r.summary().is_none() {
                        Err("stale".to_owned())
                    } else {
                        Ok((r.token, r.source.path(), Some(r.source.clone())))
                    }
                },
                Some(ActiveReview::Layout(r)) => {
                    if r.controller.stage() != ReviewStage::Previewing
                        || requested_token.is_some_and(|t| t != r.review_token)
                    {
                        Err("stale".to_owned())
                    } else {
                        Ok((r.review_token, r.component_path.clone(), None))
                    }
                },
                Some(ActiveReview::Threshold(r)) => {
                    if r.controller.stage() != ReviewStage::Previewing
                        || requested_token.is_some_and(|t| t != r.review_token)
                    {
                        Err("stale".to_owned())
                    } else {
                        Ok((r.review_token, r.module_path.clone(), None))
                    }
                },
                None => Err("no pending review".to_owned()),
            })
        }) {
            Ok(Ok(pair)) => pair,
            Ok(Err(code)) => return json!({"ok": false, "error": code}),
            Err(e) => return json!({"ok": false, "error": e}),
        };
        // Step 2: Read the current baseline strictly off the window thread.
        let current = if simulate_conflict {
            "-- external edit\n".to_owned()
        } else if let Some(source) = label {
            // Empty bytes cannot match an authorized label baseline.
            // Consume the preview as a conflict even on a missing file.
            source.read().unwrap_or_default()
        } else {
            let Ok(src) = fs::read_to_string(&path) else {
                return json!({"ok": false, "error": "unreadable baseline"});
            };
            src
        };
        // Step 3: Validate the exact same review token against live workspace state.
        self.approve_captured(expected_token, path, current)
    }

    fn approve_captured(
        &self,
        expected_token: u64,
        expected_path: std::path::PathBuf,
        current: String,
    ) -> Value {
        let step = self.call_ws(move |ws, state| match &mut state.active {
            Some(ActiveReview::Weight(r))
                if r.token == expected_token && r.source.path() == expected_path =>
            {
                Ok(r.approve(ws, &current)
                    .map(|(approved, root)| (approved, root, true)))
            },
            Some(ActiveReview::Layout(r))
                if r.review_token == expected_token
                    && r.component_path == expected_path
                    && r.controller.stage() == ReviewStage::Previewing =>
            {
                r.summary = None;
                match r.controller.approve(ws, &current) {
                    Ok(approved) => Ok(Ok((
                        approved,
                        expected_path
                            .parent()
                            .and_then(Path::parent)
                            .map(Path::to_path_buf),
                        false,
                    ))),
                    Err(err) => {
                        if let Some(inv) = r.undo_backup.take() {
                            state.layout_inverse = Some(inv);
                        }
                        Ok(Err(match err {
                            ReviewError::Conflict => "conflict".to_owned(),
                            ReviewError::Stale => "stale".to_owned(),
                            _ => "denied".to_owned(),
                        }))
                    },
                }
            },
            Some(ActiveReview::Threshold(r))
                if r.review_token == expected_token
                    && r.module_path == expected_path
                    && r.controller.stage() == ReviewStage::Previewing =>
            {
                r.summary = None;
                match r.controller.approve(ws, &current) {
                    Ok(approved) => Ok(Ok((
                        approved,
                        expected_path
                            .parent()
                            .and_then(Path::parent)
                            .and_then(Path::parent)
                            .map(Path::to_path_buf),
                        false,
                    ))),
                    Err(err) => {
                        if let Some(inv) = r.undo_backup.take() {
                            state.threshold_inverse = Some(inv);
                        }
                        match err {
                            ReviewError::Conflict => {
                                r.state = "conflict";
                                Ok(Err("conflict".to_owned()))
                            },
                            ReviewError::Stale => {
                                r.state = "denied";
                                Ok(Err("stale".to_owned()))
                            },
                            _ => {
                                r.state = "denied";
                                Ok(Err("denied".to_owned()))
                            },
                        }
                    },
                }
            },
            Some(_) => Ok(Err("stale".to_owned())),
            None => Ok(Err("no pending review".to_owned())),
        });
        let (approved, root, weight) = match step {
            Ok(Ok(pair)) => pair,
            Ok(Err(code)) => return json!({"ok": false, "error": code}),
            Err(e) => return json!({"ok": false, "error": e}),
        };
        let Some(root) = root.and_then(|p| p.canonicalize().ok()) else {
            self.publication_failed(expected_token);
            return json!({"ok": false, "error": "denied"});
        };
        let Ok(rx) = approved.commit(root, || {}) else {
            self.publication_failed(expected_token);
            return json!({"ok": false, "error": "commit_failed"});
        };
        // Dropping a receiver does not cancel a conditional write. Wait only
        // on the reviewer thread, leaving the UI and public bridge available.
        match rx.recv() {
            Ok(Ok(())) => self
                .call_ws(move |_, state| {
                    match &mut state.active {
                        Some(ActiveReview::Weight(r)) if r.token == expected_token => {
                            if !r.written() {
                                return Ok(json!({"ok":false,"error":"stale"}));
                            }
                        },
                        Some(ActiveReview::Layout(r)) if r.review_token == expected_token => {
                            let _ = r.controller.written();
                            r.undo_backup = None;
                        },
                        Some(ActiveReview::Threshold(r)) if r.review_token == expected_token => {
                            let _ = r.controller.written();
                            r.state = "written";
                            r.written = true;
                            r.undo_backup = None;
                        },
                        _ => {},
                    }
                    Ok(json!({"ok": true, "state": "written"}))
                })
                .unwrap_or_else(|e| json!({"ok": false, "error": e})),
            Ok(Err(err)) if !weight => {
                self.publication_failed(expected_token);
                json!({"ok":false,"error":format!("{err}")})
            },
            Ok(Err(_)) | Err(_) => {
                self.publication_failed(expected_token);
                json!({"ok": false, "error": "commit_failed"})
            },
        }
    }
}

fn prepare_proposal(
    ws: &Workspace,
    state: &mut HostState,
    input: &Value,
    is_undo: bool,
    sources: &SourceMap,
) -> PreparedProposal {
    if !state.reviewer_attached {
        return PreparedProposal::Reply(error_json("unsupported"));
    }
    inspector::refresh(ws, state);
    if inspector::publishing(state) {
        return PreparedProposal::Reply(error_json("stale"));
    }
    let Some(fields) = input.as_object() else {
        return PreparedProposal::Reply(error_json("invalid_request"));
    };
    let Some(revision) = fields.get("revision").and_then(Value::as_str) else {
        return PreparedProposal::Reply(error_json("invalid_request"));
    };
    match discover(ws, state, sources) {
        Discovery::Waiting => PreparedProposal::Reply(error_json("missing")),
        Discovery::PrivateLayout {
            owner,
            grant,
            revision: live_rev,
            rule,
            hit,
            ..
        } => {
            if fields.len() != 2 {
                return PreparedProposal::Reply(error_json("invalid_request"));
            }
            if live_rev != revision {
                return PreparedProposal::Reply(error_json("stale"));
            }
            let (layout_grant, component_path, component_name, intent) = if is_undo {
                let undo_source = state.layout_inverse.as_ref().or(match &state.active {
                    Some(ActiveReview::Layout(r)) => r.undo_backup.as_ref(),
                    _ => None,
                });
                let Some((inv, path, name)) =
                    undo_source.and_then(|(g, p, n)| Some((g.retry_undo()?, p.clone(), n.clone())))
                else {
                    return PreparedProposal::Reply(error_json("denied"));
                };
                (inv, path, name, None)
            } else {
                let has_undo = state.layout_inverse.is_some()
                    || matches!(
                        &state.active,
                        Some(ActiveReview::Layout(r)) if r.undo_backup.is_some()
                    );
                if has_undo {
                    return PreparedProposal::Reply(error_json("denied"));
                }
                let Some((g, path, name, _, intent)) = layout_offer_for(ws, &owner, &rule, sources)
                else {
                    return PreparedProposal::Reply(error_json("denied"));
                };
                (g, path, name, Some(intent))
            };
            let Ok((resolved_rev, row)) = hit.resolve(ws, grant) else {
                return PreparedProposal::Reply(error_json("stale"));
            };
            if resolved_rev != revision {
                return PreparedProposal::Reply(error_json("stale"));
            }
            let mut grants: Vec<CaptureGrant<'static>> = mounted_owners(ws)
                .into_iter()
                .filter(|m| {
                    ws.slot(m)
                        .and_then(|s| s.loaded_components().ok())
                        .is_some_and(|list| list.iter().any(|c| c == &component_name))
                })
                .filter_map(|m| grant_for(ws, &m).ok())
                .collect();
            if !grants.iter().any(|g| g.owner == grant.owner) {
                grants.push(grant);
            }
            let Ok((mut session, client)) = LayoutSession::open(
                ws,
                LayoutPick {
                    owner: grant.owner,
                    revision,
                    row,
                },
                &grants,
                layout_grant,
                Arc::new(|| {}),
            ) else {
                return PreparedProposal::Reply(error_json("denied"));
            };
            let Ok(pending) = client.submit(input.clone()) else {
                return PreparedProposal::Reply(error_json("denied"));
            };
            session.drain(ws);
            let Ok(ack) = pending.try_recv() else {
                return PreparedProposal::Reply(error_json("unavailable"));
            };
            if ack.get("error").is_some() {
                return PreparedProposal::Reply(ack);
            }
            let Some(proposal_id) = ack["proposal"].as_str().map(str::to_owned) else {
                return PreparedProposal::Reply(error_json("unavailable"));
            };
            let mut controller = ReviewController::new(LayoutReviewAdapter::new(
                session,
                layout_copy(&rule.feature),
            ));
            let job = match controller.prepare(ws) {
                Ok(job) => job,
                Err(ReviewError::Stale) => return PreparedProposal::Reply(error_json("stale")),
                Err(_) => return PreparedProposal::Reply(error_json("denied")),
            };
            state.archive_active("superseded");
            let review_token = state.alloc_review_token();
            let undo_backup = is_undo.then(|| state.layout_inverse.take()).flatten();
            let confirmation =
                intent.map(|i| json!({"site": rule.feature, "change": "threshold", "intent": i}));
            state.active = Some(ActiveReview::Layout(Box::new(ActiveLayoutReview {
                review_token,
                proposal_id,
                revision: revision.to_owned(),
                owner: grant.owner,
                grant,
                component_path,
                controller,
                client,
                summary: None,
                confirmation,
                undo_backup,
            })));
            PreparedProposal::Layout(review_token, job, ack)
        },
        Discovery::PublicAction {
            owner,
            grant,
            revision: live_rev,
            target,
            layout,
            ..
        } => {
            if fields.len()
                != if is_undo {
                    5
                } else {
                    6
                }
            {
                return PreparedProposal::Reply(error_json("invalid_request"));
            }
            if fields.get("owner").and_then(Value::as_str) != Some(owner.as_str()) {
                return PreparedProposal::Reply(error_json("unauthorized"));
            }
            let (Some(act), Some(id)) = (
                fields.get("action").and_then(Value::as_str),
                fields.get("id").and_then(Value::as_str),
            ) else {
                return PreparedProposal::Reply(error_json("invalid_request"));
            };
            if live_rev != revision {
                return PreparedProposal::Reply(error_json("stale"));
            }
            if (SemanticAction {
                action: act.into(),
                id: id.into(),
            }) != target
            {
                return PreparedProposal::Reply(error_json("denied"));
            }
            if (!is_undo && fields.get("change").and_then(Value::as_str) == Some("semibold"))
                || (is_undo && layout.is_none() && state.weight.is_some())
            {
                return inspector::prepare(ws, state, grant, revision, &target, is_undo);
            }
            let Some(rule) = layout else {
                return PreparedProposal::Reply(error_json("denied"));
            };
            let (mode, choice_opt, module_path, feature_name, confirmation) = if is_undo {
                let undo_source = state.threshold_inverse.as_ref().or(match &state.active {
                    Some(ActiveReview::Threshold(r)) => r.undo_backup.as_ref(),
                    _ => None,
                });
                let Some((inv, path, feature)) =
                    undo_source.and_then(|(g, p, f)| Some((g.retry_undo()?, p.clone(), f.clone())))
                else {
                    return PreparedProposal::Reply(error_json("denied"));
                };
                (inv, None, path, feature, None)
            } else {
                let has_undo = state.threshold_inverse.is_some()
                    || matches!(
                        &state.active,
                        Some(ActiveReview::Threshold(r)) if r.undo_backup.is_some()
                    );
                if has_undo || rule.shown {
                    return PreparedProposal::Reply(error_json("denied"));
                }
                let (Some(width), Some(change)) =
                    (rule.width, fields.get("change").and_then(Value::as_str))
                else {
                    return PreparedProposal::Reply(error_json("invalid_request"));
                };
                let Some((key, next, intent)) = threshold_choices(&rule.feature, width)
                    .into_iter()
                    .find(|(k, ..)| k == change)
                else {
                    return PreparedProposal::Reply(error_json("unsupported"));
                };
                let Some(path) = ws
                    .slot(&owner)
                    .and_then(|s| s.source())
                    .map(Path::to_path_buf)
                else {
                    return PreparedProposal::Reply(error_json("missing"));
                };
                let Some(source) = sources.get(&path) else {
                    return PreparedProposal::Reply(error_json("missing"));
                };
                let Some(constant) = extract_width_constant(source, &rule.feature, rule.minimum)
                else {
                    return PreparedProposal::Reply(error_json("unsupported"));
                };
                let mod_name = owner.split('#').next().unwrap_or(&owner);
                let Ok(tgrant) = ThresholdGrant::new(
                    mod_name,
                    source,
                    target,
                    &rule.feature,
                    &constant,
                    rule.minimum,
                    &[(key.as_str(), next, intent.as_str())],
                ) else {
                    return PreparedProposal::Reply(error_json("unsupported"));
                };
                let c = json!({"site": rule.feature, "change": key, "intent": intent});
                (
                    ThresholdMode::Apply(tgrant),
                    Some(key),
                    path,
                    rule.feature.clone(),
                    Some(c),
                )
            };
            let mut grants = vec![grant];
            let base = owner.split('#').next().unwrap_or(&owner);
            if base != owner
                && let Ok(bg) = grant_for(ws, base)
            {
                grants.push(bg);
            }
            let Ok(adapter) = ThresholdReviewAdapter::new(
                mode,
                grant.owner,
                revision,
                choice_opt,
                grants,
                threshold_copy(&feature_name),
            ) else {
                return PreparedProposal::Reply(error_json("unsupported"));
            };
            let mut controller = ReviewController::new(adapter);
            let job = match controller.prepare(ws) {
                Ok(job) => job,
                Err(ReviewError::Stale) => return PreparedProposal::Reply(error_json("stale")),
                Err(_) => return PreparedProposal::Reply(error_json("denied")),
            };
            state.archive_active("superseded");
            let review_token = state.alloc_review_token();
            let undo_backup = is_undo.then(|| state.threshold_inverse.take()).flatten();
            let proposal_id = format!("p{}", state.proposal_count + 1);
            let ack = json!({"proposed": true, "proposal": proposal_id, "revision": revision});
            state.active = Some(ActiveReview::Threshold(Box::new(ActiveThresholdReview {
                review_token,
                proposal_id,
                revision: revision.to_owned(),
                owner: grant.owner,
                grant,
                module_path,
                controller,
                summary: None,
                confirmation,
                state: "queued",
                written: false,
                loaded_revision: None,
                undo_backup,
            })));
            PreparedProposal::Threshold(review_token, job, ack)
        },
    }
}

fn verify_confirm_shell(confirm_path: &Path, dialog_path: &Path, summary: &ReviewSummary) -> Value {
    let Ok(dir) = tempfile::tempdir() else {
        return json!({"ok": false, "error": "tempdir"});
    };
    let components = dir.path().join("components");
    if fs::create_dir(&components).is_err() {
        return json!({"ok": false, "error": "mkdir"});
    }
    for (name, path) in [("confirm", confirm_path), ("dialog", dialog_path)] {
        if fs::copy(path, components.join(format!("{name}.luau"))).is_err() {
            return json!({"ok": false, "error": format!("copy {name}")});
        }
    }
    if fs::write(
        dir.path().join("main.luau"),
        ReviewSummary::review_shell_luau(),
    )
    .is_err()
    {
        return json!({"ok": false, "error": "write shell"});
    }
    let mut review_ws = Workspace::open(dir.path(), false);
    review_ws.set_host("review", summary.to_data());
    if !review_ws.problems().is_empty() || review_ws.has_outgoing() {
        return json!({"ok": false, "error": "confirm shell problems"});
    }
    json!({
        "ok": true, "rendered": true, "title": summary.title,
        "message": summary.message, "items": summary.items.len(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::{super::cli::connect_in_process, *},
        std::{
            sync::mpsc,
            thread,
            time::{Duration, Instant},
        },
    };

    #[test]
    fn replacing_active_review_for_same_file_invalidates_earlier_approval_token() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("mods/browser")).unwrap();
        let module_src = r#"local SIZE_MIN = 280
return mod {
    init = function() return { width = 240 } end,
    view = function(state)
        local decision = ui.width_decision {
            feature = "file_size", public = true, prop = state.width,
            constant = "SIZE_MIN", minimum = SIZE_MIN,
        }
        return ui.row {
            msg = "pick",
            semantic = { action = "file.open", id = "readme" },
            layout = decision,
            ui.text "README.md",
            decision.shown and ui.text "1.2 KB",
        }
    end,
}"#;
        let mod_path = root.join("mods/browser/main.luau");
        fs::write(&mod_path, module_src).unwrap();
        fs::write(
            root.join("main.luau"),
            r#"return mod { view = function() return ui.mount "browser" end }"#,
        )
        .unwrap();

        let mut ws = Workspace::open(root, false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let (mut agent, bridge) = connect_in_process(None);
        let (tx, rx) = mpsc::channel();
        agent.install(
            &mut ws,
            Arc::new(move || {
                let _ = tx.send(());
            }),
        );

        let b = Arc::clone(&bridge);
        let mod_path_worker = mod_path.clone();
        let (res_tx, res_rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let rev = b.handle_wire(&json!({"method": "status"}))["revision"]
                .as_str()
                .unwrap()
                .to_owned();
            // Propose choice c1 (200) and read its unique review token.
            let ack1 = b.handle_wire(&json!({
                "method": "propose_site", "owner": "browser",
                "action": "file.open", "id": "readme", "revision": rev, "change": "c1",
            }));
            assert_eq!(ack1["proposed"], true, "{ack1}");
            let sum1 = b.handle_review_command(&json!({"review": "summary"}));
            let token1 = sum1["token"].as_u64().expect("token1");

            // Public agent replaces the pending review with choice c3 (232) on the SAME file.
            let ack2 = b.handle_wire(&json!({
                "method": "propose_site", "owner": "browser",
                "action": "file.open", "id": "readme", "revision": rev, "change": "c3",
            }));
            assert_eq!(ack2["proposed"], true, "{ack2}");
            let sum2 = b.handle_review_command(&json!({"review": "summary"}));
            let token2 = sum2["token"].as_u64().expect("token2");
            assert_ne!(token1, token2);

            // Approving with the superseded token must be refused as stale (both at
            // command entry and across the off-thread baseline read window).
            let stale_cmd = b.handle_review_command(&json!({"review": "approve", "token": token1}));
            let stale_post_read =
                b.approve_captured(token1, mod_path_worker, module_src.to_owned());
            let _ = res_tx.send((stale_cmd, stale_post_read));
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        let (stale_cmd, stale_post_read) = loop {
            while rx.try_recv().is_ok() {
                let _ = agent.drain_live(&mut ws);
            }
            if let Ok(reply) = res_rx.try_recv() {
                let _ = handle.join();
                break reply;
            }
            assert!(Instant::now() < deadline, "worker timed out");
            thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(stale_cmd["ok"], false);
        assert_eq!(stale_cmd["error"], "stale");
        assert_eq!(stale_post_read["ok"], false);
        assert_eq!(stale_post_read["error"], "stale");
        assert_eq!(fs::read_to_string(&mod_path).unwrap(), module_src);
    }
}
