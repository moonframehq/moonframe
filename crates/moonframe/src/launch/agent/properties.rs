//! Trusted reviewer only. No public method grants, selects or confirms an edit.
use {super::*, crate::launch::agent::discover::find_node, moonframe_core::Node};

/// One exact source lineage, with independent receipts for each property.
/// Never infer undo authority from a value that merely looks edited.
#[derive(Clone)]
pub(in crate::launch::agent) struct History {
    source: LabelSource,
    target: SemanticAction,
    published: Arc<PatchGrant>,
    applied: Vec<InspectorEdit>,
}

pub(super) fn loaded(history: &mut Option<History>, pending: &Pending, published: Arc<PatchGrant>) {
    let mut applied = history.take().map(|h| h.applied).unwrap_or_default();
    if pending.undo {
        applied.retain(|e| *e != pending.edit);
    } else {
        applied.push(pending.edit);
    }
    if !applied.is_empty() {
        *history = Some(History {
            source: pending.source.clone(),
            target: pending.target.clone(),
            published,
            applied,
        });
    }
}

pub(super) fn declared(root: &Node, target: &SemanticAction) -> Value {
    let stack = match find_node(root, &mut |n| n.semantic_action() == Some(target)) {
        Some(Node::Stack(stack)) => stack,
        Some(Node::Button(button)) => {
            return json!({"kind":"button","disabled":button.disabled,"small":button.small});
        },
        Some(Node::Item(item)) => return json!({"kind":"item","selected":item.selected}),
        _ => return json!({"kind":"control"}),
    };
    let weight = match stack.children.as_slice() {
        [Node::Text(text)] => text.weight.map(|v| v.name()),
        _ => None,
    };
    json!({
        "kind":stack.direction.name(),
        "label_weight":weight,
        "padding":stack.frame.padding.map(|v|v.name()),
        "gap":stack.frame.gap.map(|v|v.name()),
        "width":stack.frame.width, "height":stack.frame.height,
        "grow":stack.frame.grow,
    })
}

struct Selection {
    pick: Pick,
    history: Option<History>,
    choices: Vec<(InspectorEdit, bool)>,
}

impl Selection {
    fn patch(&self, edit: InspectorEdit, undo: bool) -> Result<PatchGrant, ReviewError> {
        self.pick.source.property_grant(
            edit,
            undo,
            self.history.as_ref().map(|h| h.published.as_ref()),
        )
    }
}

// Measurements describe the actual hit (possibly the label). Declarations
// describe its enclosing, uniquely resolved public action.
fn inspect(ws: &Workspace, state: &mut HostState) -> (Value, Option<Selection>) {
    refresh(ws, state);
    let mut sheet = json!({"ok":true,"choices":[],"reason":"Pick a control in the app."});
    if let Some(ActiveReview::Weight(r)) = &state.active
        && r.visual.is_some()
    {
        sheet["state"] = json!(r.state);
    }
    let Some(hit) = current_pick() else {
        return (sheet, None);
    };
    if let Some(obs) = hit.layout {
        sheet["measured"] = json!({"renderer":obs.renderer,"bounds":obs.bounds,"visible":obs.visible,
            "clipped":obs.clipped,"occluded":obs.occluded,"focused":obs.focused});
    }
    sheet["reason"] = json!("Read only · no current public action");
    let Some((revision, target)) = hit.action else {
        return (sheet, None);
    };
    let Discovery::PublicAction {
        grant,
        revision: live,
        target: resolved,
        layout,
        ..
    } = discover(ws, state, &SourceMap::new())
    else {
        return (sheet, None);
    };
    if hit.owner != grant.owner || live != revision || resolved != target {
        sheet["reason"] = json!("Selection changed · pick again");
        return (sheet, None);
    }
    let Some(root) = ws.slot(grant.owner).and_then(|s| s.view()) else {
        return (sheet, None);
    };
    sheet["owner"] = json!(grant.owner);
    sheet["action"] = json!(target.action);
    sheet["id"] = json!(target.id);
    sheet["declared"] = declared(root, &target);
    sheet["revision"] = json!(revision);
    sheet["generation"] = json!(pick_generation());
    sheet["reason"] = json!("Read only · no supported literal or review permission");
    let pending = match &state.active {
        Some(ActiveReview::Weight(r)) => r.pending(),
        Some(ActiveReview::Threshold(r)) => matches!(
            r.controller.stage(),
            ReviewStage::Checking | ReviewStage::Previewing
        ),
        Some(ActiveReview::Layout(r)) => matches!(
            r.controller.stage(),
            ReviewStage::Checking | ReviewStage::Previewing
        ),
        None => false,
    };
    if !state.reviewer_attached
        || layout.is_some()
        || !grant.inputs.is_empty()
        || !fresh_pick(grant.owner, &revision, &target)
        || publishing(state)
        || state.threshold_inverse.is_some()
        || state.weight.as_ref().is_some_and(|o| o.patch.is_undo())
        || pending
    {
        return (sheet, None);
    }
    let Ok(source) = LabelSource::from_workspace(ws, grant.owner) else {
        return (sheet, None);
    };
    let history = state.properties.clone();
    if history
        .as_ref()
        .is_some_and(|h| h.source != source || h.target != target)
    {
        sheet["reason"] = json!("Read only · finish undo on the previous control first");
        return (sheet, None);
    }
    let choices = InspectorEdit::ALL
        .iter()
        .copied()
        .filter_map(|edit| {
            let undo = history.as_ref().is_some_and(|h| h.applied.contains(&edit));
            edit.matches(root, &target, undo).then_some((edit, undo))
        })
        .collect();
    (
        sheet,
        Some(Selection {
            pick: Pick {
                generation: pick_generation(),
                source,
                grant,
                target,
                revision,
            },
            history,
            choices,
        }),
    )
}

fn failure(code: &str) -> Value {
    json!({"ok":false,"error":code})
}

pub(in crate::launch::agent::review) fn command(bridge: &SharedBridge, cmd: &Value) -> Value {
    let preview = cmd["review"] == "preview_property";
    let field_count = if preview {
        5
    } else {
        1
    };
    if cmd.as_object().is_none_or(|o| o.len() != field_count) {
        return failure("invalid_request");
    }
    let Ok((mut sheet, selection)) = bridge.call_ws(|ws, state| Ok(inspect(ws, state))) else {
        return failure("unavailable");
    };
    let Some(selection) = selection else {
        return if preview {
            failure("stale")
        } else {
            sheet
        };
    };
    // Do I/O and construct exact candidate bytes on the reviewer worker.
    // Validate all choices against a single live capture before offering them.
    let mut patches = Vec::new();
    for &(edit, undo) in &selection.choices {
        if preview
            && (cmd["property"] != edit.site()
                || cmd["undo"] != undo
                || cmd["generation"] != sheet["generation"]
                || cmd["revision"] != sheet["revision"])
        {
            continue;
        }
        if let Ok(patch) = selection.patch(edit, undo) {
            patches.push((edit, undo, patch));
        }
    }
    if patches.is_empty() {
        return if preview {
            failure("unsupported")
        } else {
            sheet
        };
    }
    let original = selection.pick;
    let result = bridge.call_ws(move |ws, state| {
        let (_, Some(live)) = inspect(ws, state) else {
            return Err("stale".into());
        };
        let p = live.pick;
        let Some((_, _, first)) = patches.first() else {
            return Err("unsupported".into());
        };
        if p.generation != original.generation
            || p.source != original.source
            || p.grant.owner != original.grant.owner
            || p.revision != original.revision
            || p.target != original.target
            || patches.iter().any(|(edit, undo, patch)| {
                !live.choices.contains(&(*edit, *undo)) || patch.before() != first.before()
            })
            || !baseline(ws, p.grant, &p.revision, &p.source, first)
        {
            return Err("stale".into());
        }
        if preview {
            let Some((edit, _, patch)) = patches.pop() else {
                return Err("unsupported".into());
            };
            state.weight = None;
            return Ok(start(ws, state, p, patch, Some(edit)));
        }
        sheet["reason"] = Value::Null;
        let choices = patches.into_iter().map(|(edit, undo, _)| {
            json!({"property":edit.site(),"undo":undo,"detail":edit.detail(undo)})
        });
        sheet["choices"] = Value::Array(choices.collect());
        Ok(PreparedProposal::Reply(sheet))
    });
    match result {
        Ok(PreparedProposal::Reply(value)) => value,
        Ok(PreparedProposal::Weight(work)) => work.run(bridge),
        Err(_) => failure("stale"),
        _ => failure("denied"),
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
pub(in crate::launch::agent) fn measure_sheet(ws: &Workspace, state: &mut HostState) -> Value {
    inspect(ws, state).0
}
