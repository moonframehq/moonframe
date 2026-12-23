//! NDJSON wire transport and read-only / outcome protocol dispatch.

use {
    super::{
        MAX_GOAL_BYTES, current_pick,
        discover::{
            ActiveReview, Discovery, HostState, READ_SCOPE, SourceMap, candidate_source_paths,
            discover, read_sources_off_thread, redact_private_causal, threshold_choices,
        },
    },
    moonframe_core::{CaptureError, SemanticAction, Workspace},
    moonframe_providers::{
        to_json,
        window_agent::review::{ReviewBridge, ReviewStage},
    },
    serde_json::{Map, Value, json},
    std::{
        collections::BTreeSet,
        io::{BufRead, Read, Write},
        sync::Mutex,
    },
};

const MAX_LINE: u64 = 4096;
const MAX_ACTION_LINE: u64 = 32 * 1024;
const OUTCOME_STATES: &[&str] = &[
    "queued",
    "denied",
    "written",
    "loaded",
    "conflict",
    "superseded",
    "load_failed",
];

pub(super) fn error_json(code: &str) -> Value {
    json!({"error":{"code":code}})
}

fn has_duplicate_keys(raw: &[u8]) -> bool {
    let (mut keys, mut i, mut depth, mut expect_key) = (BTreeSet::new(), 0, 0usize, false);
    while i < raw.len() {
        match raw[i] {
            b'{' => {
                depth += 1;
                expect_key = depth == 1;
                i += 1;
            },
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            },
            b'[' => {
                depth += 1;
                i += 1;
            },
            b',' if depth == 1 => {
                expect_key = true;
                i += 1;
            },
            b':' if depth == 1 => {
                expect_key = false;
                i += 1;
            },
            b'"' => {
                let start = i;
                i += 1;
                while i < raw.len() {
                    if raw[i] == b'\\' {
                        if i + 1 >= raw.len() {
                            return false;
                        }
                        i += 2;
                    } else if raw[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                if depth == 1 && expect_key {
                    if let Ok(key) = serde_json::from_slice::<String>(&raw[start..i])
                        && !keys.insert(key)
                    {
                        return true;
                    }
                    expect_key = false;
                }
            },
            _ => i += 1,
        }
    }
    false
}

fn parse_wire_request(line: &[u8]) -> Result<Value, &'static str> {
    if has_duplicate_keys(line) {
        return Err("invalid_request");
    }
    let val: Value = serde_json::from_slice(line).map_err(|_| "invalid_request")?;
    let fields = val.as_object().ok_or("invalid_request")?;
    if !matches!(fields.len(), 1..=6) {
        return Err("invalid_request");
    }
    let targeted = fields.len() >= 4;
    if line.len() as u64 > MAX_LINE && !targeted {
        return Err("line_too_long");
    }
    for (k, v) in fields {
        let limit = if targeted && k == "id" {
            4096
        } else {
            1024
        };
        if k.len() > 64 || v.as_str().is_none_or(|s| s.len() > limit) {
            return Err("invalid_request");
        }
    }
    Ok(val)
}

pub(crate) struct SharedBridge {
    bridge: Mutex<ReviewBridge<HostState>>,
}

impl SharedBridge {
    pub(super) fn new(bridge: ReviewBridge<HostState>) -> Self {
        Self {
            bridge: Mutex::new(bridge),
        }
    }

    pub(super) fn call_ws<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Workspace, &mut HostState) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let mut bridge = self.bridge.lock().map_err(|_| "unavailable".to_owned())?;
        bridge.call(f)
    }

    pub(super) fn preload_sources(&self) -> SourceMap {
        let Ok(paths) = self.call_ws(|ws, _| Ok(candidate_source_paths(ws))) else {
            return SourceMap::new();
        };
        read_sources_off_thread(&paths)
    }

    pub(crate) fn handle_wire(&self, input: &Value) -> Value {
        let Some(method) = input.get("method").and_then(Value::as_str) else {
            return error_json("invalid_request");
        };
        if matches!(method, "propose_site" | "propose_site_undo") {
            return self.handle_proposal(input, method == "propose_site_undo");
        }
        let sources = if method == "describe" {
            self.preload_sources()
        } else {
            SourceMap::new()
        };
        let req = input.clone();
        self.call_ws(move |ws, state| Ok(handle_sync(ws, state, &req, &sources)))
            .unwrap_or_else(|_| error_json("unavailable"))
    }

    pub(crate) fn disconnect_peer(&self) {
        let _ = self.call_ws(|_, state| {
            let pending = match &state.active {
                Some(ActiveReview::Weight(r)) => r.pending(),
                Some(ActiveReview::Layout(r)) => matches!(
                    r.controller.stage(),
                    ReviewStage::Ready | ReviewStage::Checking | ReviewStage::Previewing
                ),
                Some(ActiveReview::Threshold(r)) => matches!(
                    r.controller.stage(),
                    ReviewStage::Ready | ReviewStage::Checking | ReviewStage::Previewing
                ),
                None => false,
            };
            if pending {
                state.archive_active("denied");
            }
            Ok(())
        });
    }
}

fn handle_sync(ws: &Workspace, state: &mut HostState, input: &Value, sources: &SourceMap) -> Value {
    let Some(fields) = input.as_object() else {
        return error_json("invalid_request");
    };
    let Some(method) = fields.get("method").and_then(Value::as_str) else {
        return error_json("invalid_request");
    };
    let empty = SourceMap::new();
    match (method, fields.len()) {
        ("describe", 1) => handle_describe(ws, state, sources),
        ("status", 1) => match discover(ws, state, &empty) {
            Discovery::Waiting => {
                json!({"state": "waiting", "proposal_count": state.proposal_count})
            },
            Discovery::PrivateLayout { revision, .. }
            | Discovery::PublicAction { revision, .. } => {
                let mut reply = json!({
                    "state": "ready", "revision": revision, "current": true,
                    "proposal_count": state.proposal_count,
                });
                if let Some(goal) = &state.goal {
                    reply["goal"] = json!(goal);
                }
                reply
            },
        },
        ("picked", 1) => match discover(ws, state, &empty) {
            Discovery::Waiting => error_json("missing"),
            Discovery::PrivateLayout { revision, .. } => {
                json!({"scope": "picked_layout", "permission": "none", "revision": revision})
            },
            Discovery::PublicAction { snapshot, .. } => snapshot,
        },
        ("actions", 1) => match discover(ws, state, &empty) {
            Discovery::PublicAction { owner, .. } => ws
                .view_actions(&owner, READ_SCOPE)
                .map(|c| to_json(&c.data()))
                .unwrap_or_else(|e| error_json(e.code())),
            Discovery::PrivateLayout { .. } => error_json("unauthorized"),
            Discovery::Waiting => error_json("missing"),
        },
        ("query", 1) => match discover(ws, state, &empty) {
            Discovery::PrivateLayout { revision, .. } => {
                json!({"scope": "picked_layout", "permission": "none", "revision": revision})
            },
            Discovery::PublicAction { .. } => error_json("invalid_request"),
            Discovery::Waiting => error_json("missing"),
        },
        ("query", 4) => handle_public_query(ws, state, fields),
        ("explain", 2) => handle_private_explain(ws, state, fields),
        ("explain", 5) => handle_public_explain(ws, state, fields),
        ("outcome", 3) => handle_outcome(ws, state, fields),
        ("publish_explanation", 3) => handle_publish_explanation(ws, state, fields),
        _ => error_json("invalid_request"),
    }
}

fn handle_describe(ws: &Workspace, state: &HostState, sources: &SourceMap) -> Value {
    let has_receipt =
        state.active.is_some() || !state.archived.is_empty() || state.last_weight.is_some();
    match discover(ws, state, sources) {
        Discovery::PrivateLayout { rule, offer, .. } => {
            let mut requests = vec![
                json!({"method":"describe"}),
                json!({"method":"status"}),
                json!({"method":"picked"}),
                json!({"method":"query"}),
                json!({"method":"explain","revision":"string"}),
                json!({"method":"publish_explanation","revision":"string","summary":"string"}),
            ];
            let mut reply = json!({
                "version": 1, "scope": "picked_layout", "action_permission": "none",
                "inspection_enabled": true, "causal_inspection": true,
            });
            let mut include_outcome = has_receipt;
            if state.reviewer_attached {
                if state.layout_inverse.is_some() {
                    requests.push(json!({"method":"propose_site_undo","revision":"string"}));
                    include_outcome = true;
                    reply["edit_site"] = json!({
                        "method": "propose_site_undo", "mode": "undo",
                        "field": "threshold", "site": rule.feature, "next": 0,
                    });
                } else if let Some((next, intent, req_text)) = offer {
                    requests.push(json!({"method":"propose_site","revision":"string"}));
                    include_outcome = true;
                    let mut site = json!({
                        "method": "propose_site", "mode": "apply", "field": "threshold",
                        "site": rule.feature, "next": next,
                        "choices": ["threshold"], "intents": { "threshold": intent },
                    });
                    if let Some(r) = req_text {
                        site["request"] = json!(r);
                    }
                    reply["edit_site"] = site;
                    reply["outcome"] = json!({
                        "states": OUTCOME_STATES,
                        "confirmation": "Verify site, choice and intent after reload.",
                    });
                }
            }
            if include_outcome {
                requests.push(json!({"method":"outcome","proposal":"string","revision":"string"}));
                if reply.get("outcome").is_none() {
                    reply["outcome"] = json!({"states": OUTCOME_STATES});
                }
            }
            reply["requests"] = Value::Array(requests);
            reply
        },
        Discovery::PublicAction {
            grant,
            revision,
            target,
            layout,
            has_apply_offer,
            ..
        } => {
            let mut requests = vec![
                json!({"method":"describe"}),
                json!({"method":"status"}),
                json!({"method":"picked"}),
                json!({"method":"actions"}),
                json!({"method":"query","owner":"string","action":"string","id":"string"}),
                json!({"method":"explain","owner":"string","action":"string","id":"string","revision":"string"}),
                json!({"method":"publish_explanation","revision":"string","summary":"string"}),
            ];
            let mut reply = json!({
                "version": 1, "scope": "picked_owner", "action_permission": "read",
                "inspection_enabled": true, "causal_inspection": true,
            });
            let mut include_outcome = has_receipt;
            if state.reviewer_attached {
                if let Some((_, _, feature)) = &state.threshold_inverse {
                    requests.push(json!({
                        "method":"propose_site_undo",
                        "owner":"string","action":"string","id":"string","revision":"string"
                    }));
                    include_outcome = true;
                    reply["edit_site"] = json!({
                        "method": "propose_site_undo", "mode": "undo",
                        "field": "threshold", "site": feature,
                    });
                } else if layout.is_none()
                    && let Some(site) =
                        super::review::inspector::describe(ws, state, grant, &revision, &target)
                {
                    let mut request = json!({
                        "method":site["method"],"owner":"string","action":"string",
                        "id":"string","revision":"string"
                    });
                    if site["mode"] == "apply" {
                        request["change"] = json!("string");
                    }
                    requests.push(request);
                    include_outcome = true;
                    reply["edit_site"] = site;
                    reply["outcome"] = json!({
                        "states":OUTCOME_STATES,
                        "confirmation":"Verify the label weight after reload."
                    });
                } else if has_apply_offer
                    && let Some(rule) = layout
                    && let Some(width) = rule.width
                {
                    let choices = threshold_choices(&rule.feature, width);
                    let keys: Vec<_> = choices.iter().map(|(k, ..)| k.clone()).collect();
                    let intents: Map<_, _> = choices
                        .into_iter()
                        .map(|(k, _, i)| (k, Value::String(i)))
                        .collect();
                    requests.push(json!({
                        "method":"propose_site",
                        "owner":"string","action":"string","id":"string","revision":"string","change":"string"
                    }));
                    include_outcome = true;
                    reply["edit_site"] = json!({
                        "method": "propose_site", "mode": "apply", "field": "threshold",
                        "site": rule.feature, "choices": keys, "intents": intents,
                    });
                    reply["outcome"] = json!({
                        "states": OUTCOME_STATES,
                        "confirmation": "Verify site, choice and intent after reload.",
                    });
                }
            }
            if include_outcome {
                requests.push(json!({"method":"outcome","proposal":"string","revision":"string"}));
                if reply.get("outcome").is_none() {
                    reply["outcome"] = json!({"states": OUTCOME_STATES});
                }
            }
            reply["requests"] = Value::Array(requests);
            reply
        },
        Discovery::Waiting => json!({
            "version": 1, "scope": "picked_owner", "action_permission": "read",
            "inspection_enabled": true, "causal_inspection": true,
            "requests": [{"method":"describe"},{"method":"status"},{"method":"picked"}],
        }),
    }
}

fn handle_public_query(ws: &Workspace, state: &HostState, fields: &Map<String, Value>) -> Value {
    let empty = SourceMap::new();
    let Discovery::PublicAction { owner, .. } = discover(ws, state, &empty) else {
        return error_json("unauthorized");
    };
    let (Some(req_owner), Some(action), Some(id)) = (
        fields.get("owner").and_then(Value::as_str),
        fields.get("action").and_then(Value::as_str),
        fields.get("id").and_then(Value::as_str),
    ) else {
        return error_json("invalid_request");
    };
    if req_owner != owner {
        return error_json("unauthorized");
    }
    ws.query_action(&owner, READ_SCOPE, &SemanticAction {
        action: action.into(),
        id: id.into(),
    })
    .map(|s| to_json(&s.data()))
    .unwrap_or_else(|e| error_json(e.code()))
}

fn handle_private_explain(ws: &Workspace, state: &HostState, fields: &Map<String, Value>) -> Value {
    let Some(revision) = fields.get("revision").and_then(Value::as_str) else {
        return error_json("invalid_request");
    };
    let empty = SourceMap::new();
    let Discovery::PrivateLayout {
        owner,
        grant,
        revision: live_rev,
        rule,
        hit,
        loaded_components,
        ..
    } = discover(ws, state, &empty)
    else {
        return error_json("missing");
    };
    if live_rev != revision {
        return error_json("stale");
    }
    let obs = current_pick()
        .filter(|p| p.owner == owner)
        .and_then(|p| p.layout);
    ws.explain_causal_hit(&hit, grant, false, obs.as_ref())
        .map(|exp| redact_private_causal(&exp, &rule, &loaded_components, &owner))
        .unwrap_or_else(|e| error_json(e.code()))
}

fn handle_public_explain(ws: &Workspace, state: &HostState, fields: &Map<String, Value>) -> Value {
    let empty = SourceMap::new();
    let Discovery::PublicAction { owner, .. } = discover(ws, state, &empty) else {
        return error_json("unauthorized");
    };
    let (Some(req_owner), Some(action), Some(id), Some(revision)) = (
        fields.get("owner").and_then(Value::as_str),
        fields.get("action").and_then(Value::as_str),
        fields.get("id").and_then(Value::as_str),
        fields.get("revision").and_then(Value::as_str),
    ) else {
        return error_json("invalid_request");
    };
    if req_owner != owner {
        return error_json("unauthorized");
    }
    let target = SemanticAction {
        action: action.into(),
        id: id.into(),
    };
    let obs = current_pick()
        .filter(|p| {
            p.owner == owner
                && p.action
                    .as_ref()
                    .is_some_and(|(r, t)| r == revision && t == &target)
        })
        .and_then(|p| p.layout);
    ws.explain_causal(
        &owner,
        READ_SCOPE,
        &target,
        revision,
        None,
        false,
        obs.as_ref(),
    )
    .and_then(|exp| {
        let mut report = to_json(&exp.data());
        moonframe_providers::window_agent::attach_timeline(
            &mut report,
            ws,
            &owner,
            READ_SCOPE,
            revision,
        )?;
        Ok(report)
    })
    .unwrap_or_else(|e| error_json(e.code()))
}

fn handle_outcome(ws: &Workspace, state: &mut HostState, fields: &Map<String, Value>) -> Value {
    let (Some(proposal), Some(revision)) = (
        fields.get("proposal").and_then(Value::as_str),
        fields.get("revision").and_then(Value::as_str),
    ) else {
        return error_json("invalid_request");
    };
    if let Some(receipt) = &state.last_weight
        && receipt["proposal"] == proposal
        && receipt["revision"] == revision
    {
        return receipt.clone();
    }
    if let Some(a) = state
        .archived
        .iter()
        .find(|r| r.proposal_id == proposal && r.revision == revision)
    {
        return json!({
            "proposal": a.proposal_id, "revision": a.revision, "state": a.state,
            "written": false, "draw": "unobserved", "presentation": "unsupported",
            "loaded_revision": null,
        });
    }
    match &mut state.active {
        Some(ActiveReview::Weight(r)) if r.identifies(proposal, revision) => {
            r.observe(ws, &mut state.weight, &mut state.properties)
        },
        Some(ActiveReview::Layout(r)) if r.proposal_id == proposal && r.revision == revision => {
            if r.controller.stage() == ReviewStage::Written {
                match ws.component_revision(r.owner, r.grant) {
                    Ok(rev) if rev != r.revision => {
                        let path = r.component_path.clone();
                        if let Ok(inverse) = r.controller.loaded(ws) {
                            let name = path
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or_default()
                                .to_owned();
                            state.layout_inverse = inverse.map(|inv| (inv, path, name));
                        }
                    },
                    Ok(_) | Err(CaptureError::Stale) => {},
                    Err(_) => r.controller.load_failed(),
                }
            }
            let req = json!({"method": "outcome", "proposal": proposal, "revision": revision});
            let Ok(pending) = r.client.submit(req) else {
                return error_json("unavailable");
            };
            r.controller.adapter_mut().drain(ws);
            let mut reply = pending
                .try_recv()
                .unwrap_or_else(|_| error_json("unavailable"));
            if reply["state"] == "loaded"
                && reply.get("confirmation").is_none()
                && let Some(c) = &r.confirmation
            {
                reply["confirmation"] = c.clone();
            }
            reply
        },
        Some(ActiveReview::Threshold(r)) if r.proposal_id == proposal && r.revision == revision => {
            if r.controller.stage() == ReviewStage::Written {
                match ws.component_revision(r.owner, r.grant) {
                    Ok(rev) if rev != r.revision => match r.controller.loaded(ws) {
                        Ok(inverse) => {
                            r.state = "loaded";
                            r.loaded_revision = Some(rev);
                            let feature = r
                                .controller
                                .summary()
                                .map(|s| s.feature.clone())
                                .unwrap_or_default();
                            state.threshold_inverse =
                                inverse.map(|inv| (inv, r.module_path.clone(), feature));
                        },
                        Err(_) => r.state = "load_failed",
                    },
                    Ok(_) | Err(CaptureError::Stale) => {},
                    Err(_) => {
                        r.controller.load_failed();
                        r.state = "load_failed";
                    },
                }
            }
            let mut reply = json!({
                "proposal": r.proposal_id, "revision": r.revision, "state": r.state,
                "written": r.written,
                "draw": if r.state == "loaded" { "observed" } else { "unobserved" },
                "presentation": "unsupported", "loaded_revision": r.loaded_revision,
            });
            if r.state == "loaded"
                && let Some(c) = &r.confirmation
            {
                reply["confirmation"] = c.clone();
            }
            reply
        },
        _ => error_json("stale"),
    }
}

fn handle_publish_explanation(
    ws: &Workspace,
    state: &HostState,
    fields: &Map<String, Value>,
) -> Value {
    let (Some(revision), Some(summary)) = (
        fields.get("revision").and_then(Value::as_str),
        fields.get("summary").and_then(Value::as_str),
    ) else {
        return error_json("invalid_request");
    };
    let trimmed = summary.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_GOAL_BYTES
        || trimmed.chars().any(|c| c.is_control() && c != '\n')
    {
        return error_json("invalid_request");
    }
    let empty = SourceMap::new();
    let live_rev = match discover(ws, state, &empty) {
        Discovery::Waiting => return error_json("missing"),
        Discovery::PrivateLayout { revision, .. } | Discovery::PublicAction { revision, .. } => {
            revision
        },
    };
    if live_rev != revision {
        return error_json("stale");
    }
    json!({"published": true, "revision": revision, "proposal_count": state.proposal_count})
}

pub(super) fn serve_ndjson(shared: &SharedBridge, mut input: impl BufRead, mut output: impl Write) {
    let mut line = Vec::new();
    loop {
        line.clear();
        match input
            .by_ref()
            .take(MAX_ACTION_LINE + 1)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => break,
            Ok(size) => {
                let reply = if size as u64 > MAX_ACTION_LINE {
                    if !line.ends_with(b"\n") {
                        let _ = input.skip_until(b'\n');
                    }
                    error_json("line_too_long")
                } else {
                    match parse_wire_request(&line) {
                        Ok(req) => shared.handle_wire(&req),
                        Err(code) => error_json(code),
                    }
                };
                if writeln!(output, "{reply}").is_err() || output.flush().is_err() {
                    break;
                }
            },
        }
    }
    shared.disconnect_peer();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_wire_request_handles_trailing_backslash_without_panicking() {
        for bad in [
            b"{\"\\".as_slice(),
            b"{\"a\\".as_slice(),
            b"{\"a\":\"b\\".as_slice(),
            b"{\"\\\"".as_slice(),
        ] {
            assert_eq!(parse_wire_request(bad), Err("invalid_request"));
        }
        assert_eq!(
            parse_wire_request(br#"{"method":"status","method":"describe"}"#),
            Err("invalid_request")
        );
        assert!(parse_wire_request(br#"{"method":"status"}"#).is_ok());
    }
}
