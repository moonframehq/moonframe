//! Public projection. Operation and batch numbers are local to this answer.
//! Never serialize thread IDs, raw operation IDs, provider names or payloads.
use {
    moonframe_core::{
        ActionError, ActionScope, Workspace,
        causal::{Origin, Renderer, ResultSource, Step},
    },
    serde_json::{Value, json},
    std::collections::BTreeMap,
};

/// For hosts that already authorized this public action's causal explanation.
/// The same scope and revision are checked again before reading any history.
pub fn attach_timeline(
    report: &mut Value,
    ws: &Workspace,
    owner: &str,
    scope: ActionScope<'_>,
    revision: &str,
) -> Result<(), ActionError> {
    let Some(history) = ws.causal_history(owner, scope, revision)? else {
        return Ok(());
    };
    let construction = ws
        .causal_construction(owner, scope, revision)?
        .map(|(renderer, pass)| {
            let renderer = match renderer {
                Renderer::Gpui => "gpui",
                Renderer::Rune => "rune",
            };
            json!({"renderer": renderer, "pass": pass, "stage": "elements"})
        });
    let mut ids = BTreeMap::new();
    for step in &history.steps {
        let mut remember = |id| {
            let next = ids.len() + 1;
            ids.entry(id).or_insert(next);
        };
        match *step {
            Step::Request { id, .. } => remember(id),
            Step::Update { id, batch, .. } => {
                remember(id);
                remember(batch);
            },
            Step::Draw {
                batch: Some(id), ..
            } => remember(id),
            Step::Draw { batch: None, .. } => {},
        }
    }
    let local = |id| ids.get(&id).copied();
    let mut workers = Vec::new();
    let mut steps = Vec::with_capacity(history.steps.len());
    for step in history.steps {
        let mut result = |source: ResultSource| {
            let version = source.input.map(|input| {
                let worker = input.worker.map(|thread| {
                    if let Some(index) = workers.iter().position(|w| *w == thread) {
                        index + 1
                    } else {
                        workers.push(thread);
                        workers.len()
                    }
                });
                json!({"worker":worker, "request":input.revision.request,
                    "generation":input.revision.generation, "dispatch_observed":input.dispatch.is_some()})
            });
            let request = source.request.and_then(local);
            json!({"kind":"provider", "request":request, "input":version,
                "response":if request.is_some() { "accepted" } else { "unknown" }})
        };
        let mut origin = |from| match from {
            Origin::Unknown => json!({"kind":"unknown"}),
            Origin::Control => json!({"kind":"dispatch"}),
            Origin::Provider(source) => result(source),
            Origin::Update(id) => json!({"kind":"update", "id":local(id)}),
        };
        let item = match step {
            Step::Draw {
                revision: built,
                cause,
                batch,
                update_count,
                changed_keys,
                provider,
            } => {
                let provider = provider.map(result);
                json!({"stage":"draw", "current":built.as_deref()==Some(revision),
                    "succeeded":built.is_some(), "cause":cause, "batch":batch.and_then(local),
                    "updates":update_count, "changed_keys":changed_keys, "provider":provider})
            },
            Step::Request { id, origin: from } => {
                let from = origin(from);
                json!({"stage":"request", "id":local(id), "origin":from})
            },
            Step::Update {
                id,
                origin: from,
                batch,
                succeeded,
            } => {
                let from = origin(from);
                json!({"stage":"update", "id":local(id), "batch":local(batch),
                    "origin":from, "succeeded":succeeded})
            },
        };
        steps.push(item);
    }
    report["observed"]["timeline"] = json!({
        "steps":steps, "truncated":history.truncated, "construction":construction,
        "presentation":"unknown", "physical_input":"unknown"
    });
    Ok(())
}
