//! Full public-protocol WindowAgent v1 NDJSON session for an unfamiliar external
//! agent. Runs on a dedicated thread so the UI thread never blocks on stdio.
//! Never exposes Luau source, constant names, disk paths, or approval tickets.

use {
    crate::journey::{MINIMUM, OPTIONS, Review, Worker, window::FILES_OWNER},
    moonframe_core::SemanticAction,
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        io::{self, BufRead, Read, Write},
        sync::Arc,
        thread,
    },
};

const MAX_LINE: usize = 4096;

pub(crate) enum ReceiptState {
    Queued,
    Denied,
    Conflict,
    Superseded,
    Written,
    Loaded(String),
}

pub(crate) struct AgentReceipt {
    pub id: String,
    pub ticket: u64,
    pub revision: String,
    pub target: SemanticAction,
    pub expected_minimum: u32,
    pub state: ReceiptState,
    pub confirmation: Option<Value>,
}

fn error(code: &str) -> Value {
    json!({"error":{"code":code}})
}

fn allowed_choices(width: u32) -> Vec<(String, u32, String)> {
    OPTIONS
        .iter()
        .copied()
        .filter(|m| *m <= width)
        .enumerate()
        .map(|(i, m)| {
            (
                format!("c{}", i + 1),
                m,
                format!("Show file sizes from {m} points"),
            )
        })
        .collect()
}

fn describe(worker: &mut Worker) -> Value {
    let mut requests = vec![
        json!({"method":"describe"}),
        json!({"method":"status"}),
        json!({"method":"picked"}),
        json!({"method":"query","owner":"string","action":"string","id":"string"}),
        json!({"method":"explain","owner":"string","action":"string","id":"string","revision":"string"}),
        json!({"method":"publish_explanation","revision":"string","summary":"string"}),
    ];
    let mut reply = json!({
        "version": 1,
        "scope": "picked_owner",
        "action_permission": "read",
        "inspection_enabled": true,
    });
    let mut include_outcome = !worker.receipts.is_empty();
    if worker.applied.is_some() {
        requests.push(json!({
            "method":"propose_site_undo",
            "owner":"string","action":"string","id":"string","revision":"string"
        }));
        include_outcome = true;
        reply["edit_site"] = json!({
            "method":"propose_site_undo",
            "mode":"undo",
            "field":"threshold",
            "site":"file_size"
        });
    } else if let Ok(Some(snap)) = worker.window.snapshot()
        && let Some(layout) = snap.layout
        && !layout.shown
    {
        let choices = allowed_choices(layout.width);
        if !choices.is_empty() {
            let keys: Vec<_> = choices.iter().map(|(k, ..)| k.clone()).collect();
            let mut intents = serde_json::Map::new();
            for (k, _, intent) in choices {
                intents.insert(k, Value::String(intent));
            }
            requests.push(json!({
                "method":"propose_site",
                "owner":"string","action":"string","id":"string","revision":"string","change":"string"
            }));
            include_outcome = true;
            reply["edit_site"] = json!({
                "method":"propose_site",
                "mode":"apply",
                "field":"threshold",
                "site":"file_size",
                "choices":keys,
                "intents":intents
            });
            reply["outcome"] = json!({
                "states":["queued","denied","written","loaded","conflict","superseded","load_failed"],
                "confirmation":"Verify site, choice and intent after reload."
            });
        }
    }
    if include_outcome {
        requests.push(json!({"method":"outcome","proposal":"string","revision":"string"}));
        if reply.get("outcome").is_none() {
            reply["outcome"] = json!({
                "states":["queued","denied","written","loaded","conflict","superseded","load_failed"]
            });
        }
    }
    reply["requests"] = Value::Array(requests);
    reply
}

fn target_from(fields: &serde_json::Map<String, Value>) -> Option<(&str, SemanticAction)> {
    let owner = fields.get("owner")?.as_str()?;
    let action = fields.get("action")?.as_str()?;
    let id = fields.get("id")?.as_str()?;
    Some((owner, SemanticAction {
        action: action.into(),
        id: id.into(),
    }))
}

pub(crate) fn handle(worker: &mut Worker, host: Option<&Handle>, input: &Value) -> Value {
    let Some(fields) = input.as_object() else {
        return error("invalid_request");
    };
    let Some(method) = fields.get("method").and_then(Value::as_str) else {
        return error("invalid_request");
    };
    match (method, fields.len()) {
        ("describe", 1) => describe(worker),
        ("status", 1) => match worker.window.snapshot() {
            Ok(Some(snap)) => json!({
                "state":"ready",
                "revision":snap.revision,
                "current":true,
                "goal":snap.goal,
                "proposal_count":worker.proposal_count
            }),
            Ok(None) => json!({
                "state":"waiting",
                "tree_ready":worker.window.tree_ready(),
                "proposal_count":worker.proposal_count
            }),
            Err(_) => error("unavailable"),
        },
        ("picked", 1) => match worker.window.snapshot() {
            Ok(Some(snap)) => snap.snapshot,
            Ok(None) => error("missing"),
            Err(code) => error(&code),
        },
        ("query", 4) => {
            let Some((owner, target)) = target_from(fields) else {
                return error("invalid_request");
            };
            match worker.window.query_action(owner, target) {
                Ok(snap) => snap,
                Err(code) => error(&code),
            }
        },
        ("explain", 5) => {
            let Some((owner, target)) = target_from(fields) else {
                return error("invalid_request");
            };
            let Some(revision) = fields.get("revision").and_then(Value::as_str) else {
                return error("invalid_request");
            };
            match worker.window.explain_action(owner, target, revision) {
                Ok(report) => report,
                Err(code) => error(&code),
            }
        },
        ("propose_site", 6) => {
            let Some((owner, target)) = target_from(fields) else {
                return error("invalid_request");
            };
            let Some(revision) = fields.get("revision").and_then(Value::as_str) else {
                return error("invalid_request");
            };
            let Some(change) = fields.get("change").and_then(Value::as_str) else {
                return error("invalid_request");
            };
            if owner != FILES_OWNER {
                return error("unauthorized");
            }
            if worker.applied.is_some() {
                return error("denied");
            }
            let Ok(Some(snap)) = worker.window.snapshot() else {
                return error("missing");
            };
            if snap.revision != revision {
                return error("stale");
            }
            if snap.target != target {
                return error("denied");
            }
            let Some(layout) = snap.layout else {
                return error("denied");
            };
            if layout.shown {
                return error("denied");
            }
            let Some((_, next, intent)) = allowed_choices(layout.width)
                .into_iter()
                .find(|(key, ..)| key == change)
            else {
                return error("unsupported");
            };
            let Some(pick) = snap.to_pick() else {
                return error("denied");
            };
            worker.supersede_queued();
            let preview = worker.prepare(pick, Some(next));
            match preview {
                Ok(reply) => {
                    let ticket = worker.pending.unwrap_or(worker.seq);
                    worker.proposal_count += 1;
                    let id = format!("p{}", worker.proposal_count);
                    worker.receipts.push(AgentReceipt {
                        id: id.clone(),
                        ticket,
                        revision: revision.to_owned(),
                        target,
                        expected_minimum: next,
                        state: ReceiptState::Queued,
                        confirmation: Some(json!({
                            "site":"file_size","change":change,"intent":intent
                        })),
                    });
                    if let Some(host) = host {
                        worker.publish(host, Ok(reply));
                    }
                    json!({"proposed":true,"proposal":id,"revision":revision})
                },
                Err(_) => error("stale"),
            }
        },
        ("propose_site_undo", 5) => {
            let Some((owner, target)) = target_from(fields) else {
                return error("invalid_request");
            };
            let Some(revision) = fields.get("revision").and_then(Value::as_str) else {
                return error("invalid_request");
            };
            if owner != FILES_OWNER {
                return error("unauthorized");
            }
            let Some(original_target) = worker.applied.as_ref().map(|a| a.pick.target.clone())
            else {
                return error("denied");
            };
            let Ok(Some(snap)) = worker.window.snapshot() else {
                return error("missing");
            };
            if snap.revision != revision {
                return error("stale");
            }
            if snap.target != target {
                return error("denied");
            }
            let Ok(pick) = worker.window.inspect(Some(original_target)) else {
                return error("missing");
            };
            worker.supersede_queued();
            let preview = worker.prepare(pick, None);
            match preview {
                Ok(reply) => {
                    let ticket = worker.pending.unwrap_or(worker.seq);
                    worker.proposal_count += 1;
                    let id = format!("p{}", worker.proposal_count);
                    worker.receipts.push(AgentReceipt {
                        id: id.clone(),
                        ticket,
                        revision: revision.to_owned(),
                        target,
                        expected_minimum: MINIMUM,
                        state: ReceiptState::Queued,
                        confirmation: None,
                    });
                    if let Some(host) = host {
                        worker.publish(host, Ok(reply));
                    }
                    json!({"proposed":true,"proposal":id,"revision":revision})
                },
                Err(_) => error("stale"),
            }
        },
        ("outcome", 3) => {
            let Some(proposal) = fields.get("proposal").and_then(Value::as_str) else {
                return error("invalid_request");
            };
            let Some(revision) = fields.get("revision").and_then(Value::as_str) else {
                return error("invalid_request");
            };
            let Some(index) = worker
                .receipts
                .iter()
                .position(|r| r.id == proposal && r.revision == revision)
            else {
                return error("stale");
            };
            if matches!(worker.receipts[index].state, ReceiptState::Written) {
                let target = worker.receipts[index].target.clone();
                let expected = worker.receipts[index].expected_minimum;
                let before = worker.receipts[index].revision.clone();
                if let Ok(Some(current)) =
                    worker.window.loaded_revision_for(target, expected, &before)
                {
                    worker.receipts[index].state = ReceiptState::Loaded(current);
                }
            }
            let receipt = &worker.receipts[index];
            match &receipt.state {
                ReceiptState::Queued => json!({
                    "proposal":receipt.id,"revision":receipt.revision,"state":"queued",
                    "written":false,"draw":"unobserved","presentation":"unsupported",
                    "loaded_revision":null
                }),
                ReceiptState::Denied => json!({
                    "proposal":receipt.id,"revision":receipt.revision,"state":"denied",
                    "written":false,"draw":"unobserved","presentation":"unsupported",
                    "loaded_revision":null
                }),
                ReceiptState::Conflict => json!({
                    "proposal":receipt.id,"revision":receipt.revision,"state":"conflict",
                    "written":false,"draw":"unobserved","presentation":"unsupported",
                    "loaded_revision":null
                }),
                ReceiptState::Superseded => json!({
                    "proposal":receipt.id,"revision":receipt.revision,"state":"superseded",
                    "written":false,"draw":"unobserved","presentation":"unsupported",
                    "loaded_revision":null
                }),
                ReceiptState::Written => json!({
                    "proposal":receipt.id,"revision":receipt.revision,"state":"written",
                    "written":true,"draw":"unobserved","presentation":"unsupported",
                    "loaded_revision":null
                }),
                ReceiptState::Loaded(loaded_rev) => {
                    let mut reply = json!({
                        "proposal":receipt.id,"revision":receipt.revision,"state":"loaded",
                        "written":true,"draw":"observed","presentation":"unsupported",
                        "loaded_revision":loaded_rev
                    });
                    if let Some(confirm) = &receipt.confirmation {
                        reply["confirmation"] = confirm.clone();
                    }
                    reply
                },
            }
        },
        ("publish_explanation", 3) => {
            let Some(revision) = fields.get("revision").and_then(Value::as_str) else {
                return error("invalid_request");
            };
            let Some(summary) = fields.get("summary").and_then(Value::as_str) else {
                return error("invalid_request");
            };
            let trimmed = summary.trim();
            if trimmed.is_empty()
                || trimmed.len() > 512
                || trimmed.chars().any(|c| c.is_control() && c != '\n')
            {
                return error("invalid_request");
            }
            let Ok(Some(snap)) = worker.window.snapshot() else {
                return error("missing");
            };
            if snap.revision != revision {
                return error("stale");
            }
            if let Some(host) = host {
                let mut ui_reply = json!({
                    "phase":"agent_note",
                    "name":snap.label,
                    "summary":trimmed,
                    "hasLayout":snap.layout.is_some(),
                });
                if let Some(layout) = snap.layout {
                    ui_reply["width"] = json!(layout.width);
                    ui_reply["minimum"] = json!(layout.minimum);
                    ui_reply["shown"] = json!(layout.shown);
                }
                worker.publish(host, Ok(ui_reply));
            }
            json!({
                "published":true,
                "revision":revision,
                "proposal_count":worker.proposal_count
            })
        },
        _ => error("invalid_request"),
    }
}

/// Retire any queued agent preview and deny its receipt when the agent
/// connection closes (EOF or write failure). Completed/written edits stay intact.
pub(crate) fn disconnect(worker: &mut Worker, host: Option<&Handle>) {
    let mut retired_tickets = Vec::new();
    for receipt in &mut worker.receipts {
        if matches!(receipt.state, ReceiptState::Queued) {
            receipt.state = ReceiptState::Denied;
            retired_tickets.push(receipt.ticket);
        }
    }
    if retired_tickets.is_empty() {
        return;
    }
    if let Some(pending_ticket) = worker.pending
        && retired_tickets.contains(&pending_ticket)
    {
        worker.pending = None;
        let _ = worker.window.discard();
        if let Some(host) = host {
            worker.publish(host, Ok(json!({"phase":"rejected"})));
        }
    } else {
        let _ = worker.window.discard();
    }
}

pub(crate) fn start(review: &Review, host: Handle) -> Result<(), String> {
    let worker = Arc::downgrade(&review.0);
    thread::Builder::new()
        .name("explorer-agent".into())
        .spawn(move || {
            let mut reader = io::stdin().lock();
            let mut stdout = io::stdout().lock();
            loop {
                let mut line = Vec::new();
                match reader
                    .by_ref()
                    .take((MAX_LINE + 1) as u64)
                    .read_until(b'\n', &mut line)
                {
                    Ok(0) => break,
                    Ok(_) => {},
                    Err(_) => break,
                }
                let reply = if line.len() > MAX_LINE || line.last() != Some(&b'\n') {
                    error("invalid_request")
                } else {
                    match serde_json::from_slice::<Value>(&line) {
                        Ok(input) => {
                            let Some(worker_arc) = worker.upgrade() else {
                                break;
                            };
                            let Ok(mut guard) = worker_arc.lock() else {
                                break;
                            };
                            handle(&mut guard, Some(&host), &input)
                        },
                        Err(_) => error("invalid_request"),
                    }
                };
                if writeln!(stdout, "{reply}").is_err() || stdout.flush().is_err() {
                    break;
                }
            }
            if let Some(worker_arc) = worker.upgrade()
                && let Ok(mut guard) = worker_arc.lock()
            {
                disconnect(&mut guard, Some(&host));
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}
