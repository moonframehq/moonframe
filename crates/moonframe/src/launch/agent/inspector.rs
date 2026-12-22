//! Reviewed edits on an explicitly picked public action.
//! The public protocol selects a closed choice. Only the reviewer socket
//! can issue a grant, reject a preview, or approve its exact token.

#[path = "properties.rs"]
pub(in crate::launch::agent) mod properties;

use {
    super::{
        super::{
            cli::pick_generation,
            current_pick,
            discover::{ActiveReview, Discovery, HostState, READ_SCOPE, SourceMap, discover},
            session::{SharedBridge, error_json},
        },
        PreparedProposal,
    },
    moonframe_core::{CaptureGrant, SemanticAction, Weight, Workspace},
    moonframe_providers::window_agent::{
        proposal::patch::PatchGrant,
        review::{
            ApprovedReview, InspectorEdit, LabelSource, PatchReviewAdapter, PatchReviewJob,
            ReviewController, ReviewCopy, ReviewError, ReviewStage, ReviewSummary,
        },
    },
    serde_json::{Value, json},
    std::{path::PathBuf, sync::Arc},
};

const SITE: &str = "label_weight";
const INTENT: &str = "Emphasize the picked label with semibold text";

pub(in crate::launch::agent) struct Offer {
    generation: u64,
    source: LabelSource,
    owner: &'static str,
    target: SemanticAction,
    revision: String,
    patch: PatchGrant,
}

struct Pick {
    generation: u64,
    source: LabelSource,
    grant: CaptureGrant<'static>,
    target: SemanticAction,
    revision: String,
}

fn fresh_pick(owner: &str, revision: &str, target: &SemanticAction) -> bool {
    current_pick().is_some_and(|pick| {
        pick.owner == owner
            && pick
                .action
                .as_ref()
                .is_some_and(|(r, t)| r == revision && t == target)
            && pick.layout.is_some_and(|obs| {
                !obs.occluded
                    && obs.bounds.iter().all(|v| v.is_finite())
                    && obs.bounds[2] > 0.0
                    && obs.bounds[3] > 0.0
                    && obs.visible.iter().all(|v| v.is_finite())
                    && obs.visible[2] > 0.0
                    && obs.visible[3] > 0.0
            })
    })
}

fn weight(ws: &Workspace, owner: &str, target: &SemanticAction) -> Option<Weight> {
    ws.query_action(owner, READ_SCOPE, target).ok()?;
    LabelSource::weight(ws.slot(owner)?.view()?, target)
}

fn pick(ws: &Workspace, state: &mut HostState, revision: &str) -> Option<Pick> {
    refresh(ws, state);
    if state.properties.is_some()
        || !state.reviewer_attached
        || publishing(state)
        || state.threshold_inverse.is_some()
        || state
            .weight
            .as_ref()
            .is_some_and(|offer| offer.patch.is_undo())
        || matches!(&state.active, Some(ActiveReview::Weight(r)) if r.pending())
    {
        return None;
    }
    let Discovery::PublicAction {
        grant,
        revision: live,
        target,
        layout: None,
        ..
    } = discover(ws, state, &SourceMap::new())
    else {
        return None;
    };
    // This first policy authorizes no application-provided input keys.
    if !grant.inputs.is_empty()
        || live != revision
        || !fresh_pick(grant.owner, revision, &target)
        || weight(ws, grant.owner, &target) != Some(Weight::Normal)
    {
        return None;
    }
    Some(Pick {
        generation: pick_generation(),
        source: LabelSource::from_workspace(ws, grant.owner).ok()?,
        grant,
        target,
        revision: live,
    })
}

/// Called exclusively by handle_review_command, never by handle_wire.
pub(super) fn grant(bridge: &SharedBridge, cmd: &Value) -> Value {
    let Some(revision) = cmd["revision"].as_str().map(str::to_owned) else {
        return json!({"ok":false,"error":"invalid_request"});
    };
    if cmd.as_object().is_none_or(|fields| fields.len() != 2) || revision.len() > 64 {
        return json!({"ok":false,"error":"invalid_request"});
    }
    let Ok(Some(original)) = bridge.call_ws(move |ws, state| Ok(pick(ws, state, &revision))) else {
        return json!({"ok":false,"error":"denied"});
    };
    let Ok(patch) = original.source.grant() else {
        return json!({"ok":false,"error":"unsupported"});
    };
    bridge
        .call_ws(move |ws, state| {
            let Some(live) = pick(ws, state, &original.revision) else {
                return Ok(json!({"ok":false,"error":"stale"}));
            };
            if live.generation != original.generation
                || live.source != original.source
                || live.grant.owner != original.grant.owner
                || live.target != original.target
                || !baseline(ws, live.grant, &live.revision, &live.source, &patch)
            {
                return Ok(json!({"ok":false,"error":"stale"}));
            }
            state.weight = Some(Offer {
                generation: live.generation,
                owner: live.grant.owner,
                source: live.source,
                target: live.target,
                revision: live.revision,
                patch,
            });
            Ok(json!({"ok":true,"site":SITE}))
        })
        .unwrap_or_else(|_| json!({"ok":false,"error":"unavailable"}))
}

fn baseline(
    ws: &Workspace,
    grant: CaptureGrant<'static>,
    revision: &str,
    source: &LabelSource,
    patch: &PatchGrant,
) -> bool {
    ws.capture_component(grant.owner, revision, grant)
        .and_then(|draw| draw.checked_module_path(ws, grant, grant.owner, patch.before()))
        .is_ok_and(|path| path == source.path())
}

impl Offer {
    fn matches(
        &self,
        ws: &Workspace,
        grant: CaptureGrant<'static>,
        revision: &str,
        target: &SemanticAction,
    ) -> bool {
        let undo = self.patch.is_undo();
        self.owner == grant.owner
            && grant.inputs.is_empty()
            && self.target == *target
            && (undo || (self.revision == revision && self.generation == pick_generation()))
            && fresh_pick(grant.owner, revision, target)
            && LabelSource::from_workspace(ws, grant.owner).is_ok_and(|s| s == self.source)
            && weight(ws, grant.owner, target)
                == Some(if undo {
                    Weight::Semibold
                } else {
                    Weight::Normal
                })
            && baseline(ws, grant, revision, &self.source, &self.patch)
    }
}

pub(in crate::launch::agent) fn describe(
    ws: &Workspace,
    state: &HostState,
    grant: CaptureGrant<'static>,
    revision: &str,
    target: &SemanticAction,
) -> Option<Value> {
    let offer = state.weight.as_ref()?;
    if publishing(state) || !offer.matches(ws, grant, revision, target) {
        return None;
    }
    Some(if offer.patch.is_undo() {
        json!({
            "method":"propose_site_undo","mode":"undo","site":SITE,
            "field":"weight","current":"semibold","next":"normal"
        })
    } else {
        json!({
            "method":"propose_site","mode":"apply","site":SITE,
            "field":"weight","current":"normal","next":"semibold",
            "choices":["semibold"],"intents":{"semibold":INTENT}
        })
    })
}

// A disconnected client may never ask for its receipt. Settle the old
// publication before deciding whether the next proposal can start.
pub(super) fn refresh(ws: &Workspace, state: &mut HostState) {
    if let Some(ActiveReview::Weight(r)) = &mut state.active {
        if r.pending() && !r.still_picked() {
            r.archive("denied");
        } else if r.controller.stage() == ReviewStage::Written {
            r.observe(ws, &mut state.weight, &mut state.properties);
        }
    }
}

pub(super) fn publishing(state: &HostState) -> bool {
    match &state.active {
        Some(ActiveReview::Weight(r)) => {
            matches!(
                r.controller.stage(),
                ReviewStage::Approved | ReviewStage::Written
            )
        },
        Some(ActiveReview::Threshold(r)) => matches!(
            r.controller.stage(),
            ReviewStage::Approved | ReviewStage::Written
        ),
        Some(ActiveReview::Layout(r)) => matches!(
            r.controller.stage(),
            ReviewStage::Approved | ReviewStage::Written
        ),
        None => false,
    }
}

pub(in crate::launch::agent) struct Pending {
    generation: u64,
    pub(super) token: u64,
    pub(super) source: LabelSource,
    grant: CaptureGrant<'static>,
    target: SemanticAction,
    revision: String,
    proposal: String,
    undo: bool,
    visual: Option<Arc<PatchGrant>>,
    edit: InspectorEdit,
    controller: ReviewController<PatchReviewAdapter>,
    state: &'static str,
    loaded: Option<String>,
}

pub(super) struct Work {
    token: u64,
    target: SemanticAction,
    undo: bool,
    edit: InspectorEdit,
    job: PatchReviewJob,
}

pub(super) fn prepare(
    ws: &Workspace,
    state: &mut HostState,
    grant: CaptureGrant<'static>,
    revision: &str,
    target: &SemanticAction,
    undo: bool,
) -> PreparedProposal {
    let Some(offer) = &state.weight else {
        return PreparedProposal::Reply(error_json("denied"));
    };
    if offer.patch.is_undo() != undo
        || !offer.matches(ws, grant, revision, target)
        || state.threshold_inverse.is_some()
    {
        return PreparedProposal::Reply(error_json("denied"));
    }
    let pick = Pick {
        generation: pick_generation(),
        source: offer.source.clone(),
        grant,
        target: target.clone(),
        revision: revision.into(),
    };
    let patch = offer.patch.clone();
    start(ws, state, pick, patch, None)
}

fn start(
    ws: &Workspace,
    state: &mut HostState,
    pick: Pick,
    patch: PatchGrant,
    visual: Option<InspectorEdit>,
) -> PreparedProposal {
    let Pick {
        generation,
        source,
        grant,
        target,
        revision,
    } = pick;
    let undo = patch.is_undo();
    let edit = visual.unwrap_or(InspectorEdit::LabelWeight);
    let copy = ReviewCopy::new(
        match edit {
            InspectorEdit::LabelWeight => "picked label weight",
            InspectorEdit::Padding => "picked control padding",
        },
        "Checked preview",
        edit.detail(undo),
        "Unchanged",
    );
    let visual = visual.map(|_| Arc::new(patch.clone()));
    let adapter = PatchReviewAdapter::new(patch, vec![grant], copy)
        .with_consumer_labels(vec!["Picked control".into()]);
    let mut controller = ReviewController::new(adapter);
    let job = match controller.prepare(ws) {
        Ok(job) => job,
        Err(ReviewError::Stale) => return PreparedProposal::Reply(error_json("stale")),
        Err(_) => return PreparedProposal::Reply(error_json("denied")),
    };
    state.archive_active("superseded");
    let token = state.alloc_review_token();
    state.active = Some(ActiveReview::Weight(Box::new(Pending {
        generation,
        token,
        source,
        grant,
        target: target.clone(),
        revision,
        proposal: format!("w{token}"),
        undo,
        visual,
        edit,
        controller,
        state: "queued",
        loaded: None,
    })));
    PreparedProposal::Weight(Box::new(Work {
        token,
        target,
        undo,
        edit,
        job,
    }))
}

impl Work {
    pub(super) fn run(self: Box<Self>, bridge: &SharedBridge) -> Value {
        let Work {
            token,
            target,
            undo,
            edit,
            job,
        } = *self;
        let mut sample = None;
        let checked = job.run_inert(|_, old, new| {
            edit.verify(old, new, &target, undo)?;
            sample = Some(properties::declared(new, &target));
            Ok(())
        });
        bridge
            .call_ws(move |ws, state| {
                let Some(ActiveReview::Weight(r)) = &mut state.active else {
                    return Ok(error_json("stale"));
                };
                if r.token != token || r.controller.stage() != ReviewStage::Checking {
                    return Ok(error_json("stale"));
                }
                if !r.still_picked() {
                    r.archive("denied");
                    return Ok(error_json("stale"));
                }
                let preview = checked.and_then(|checked| {
                    r.controller.finish(ws, checked).map(|(_, preview)| preview)
                });
                match preview {
                    Ok(preview) if preview.changed_consumers == 1 && preview.views.len() == 1 => {
                        if r.visual.is_some() {
                            return Ok(json!({"ok":true,"token":token,"sample":sample,"detail":edit.detail(undo),"undo":undo,"property":edit.site()}));
                        }
                        state.proposal_count += 1;
                        Ok(json!({
                            "proposed":true,"proposal":r.proposal,"revision":r.revision
                        }))
                    },
                    Err(ReviewError::Stale) => {
                        r.archive("denied");
                        Ok(error_json("stale"))
                    },
                    _ => {
                        r.archive("denied");
                        Ok(error_json("unsupported"))
                    },
                }
            })
            .unwrap_or_else(|_| error_json("unavailable"))
    }
}

impl Pending {
    fn still_picked(&self) -> bool {
        self.generation == pick_generation()
            && fresh_pick(self.grant.owner, &self.revision, &self.target)
    }

    pub(in crate::launch::agent) fn pending(&self) -> bool {
        matches!(
            self.controller.stage(),
            ReviewStage::Checking | ReviewStage::Previewing
        )
    }

    pub(super) fn summary(&self) -> Option<(u64, &ReviewSummary)> {
        (self.controller.stage() == ReviewStage::Previewing)
            .then(|| self.controller.summary().map(|s| (self.token, s)))
            .flatten()
    }

    pub(in crate::launch::agent) fn archive(&mut self, state: &'static str) {
        if self.pending() {
            self.controller.reject();
            self.state = state;
        } else if self.approved() {
            // The host drops this controller only after a failed publication.
            self.state = state;
        }
    }

    pub(super) fn reject(&mut self, token: Option<u64>) -> Value {
        if token != Some(self.token) || self.summary().is_none() {
            return json!({"ok":false,"error":"stale"});
        }
        self.archive("denied");
        json!({"ok":true,"state":"denied"})
    }

    pub(super) fn approve(
        &mut self,
        ws: &Workspace,
        current: &str,
    ) -> Result<(ApprovedReview, Option<PathBuf>), String> {
        if self.summary().is_none() {
            return Err("stale".into());
        }
        if !self.still_picked()
            || !LabelSource::from_workspace(ws, self.grant.owner)
                .is_ok_and(|source| source == self.source)
        {
            self.archive("denied");
            return Err("stale".into());
        }
        match self.controller.approve(ws, current) {
            Ok(approved) => Ok((approved, Some(self.source.root().to_path_buf()))),
            Err(ReviewError::Conflict) => {
                self.state = "conflict";
                Err("conflict".into())
            },
            Err(err) => {
                self.state = "denied";
                Err(if err == ReviewError::Stale {
                    "stale"
                } else {
                    "denied"
                }
                .into())
            },
        }
    }

    pub(super) fn written(&mut self) -> bool {
        if self.controller.written().is_err() {
            return false;
        }
        self.state = "written";
        true
    }

    pub(super) fn approved(&self) -> bool {
        self.controller.stage() == ReviewStage::Approved
    }

    pub(in crate::launch::agent) fn is_visual(&self) -> bool {
        self.visual.is_some()
    }

    pub(in crate::launch::agent) fn identifies(&self, proposal: &str, revision: &str) -> bool {
        !self.is_visual() && self.proposal == proposal && self.revision == revision
    }

    pub(in crate::launch::agent) fn receipt(&self) -> Value {
        let mut reply = json!({
            "proposal":self.proposal,"revision":self.revision,"state":self.state,
            "written":matches!(self.state, "written" | "loaded" | "load_failed"),
            "draw":"unobserved","presentation":"unsupported","loaded_revision":self.loaded
        });
        if self.state == "loaded" && self.visual.is_none() {
            reply["confirmation"] = json!({
                "site":SITE,
                "change":if self.undo { "normal" } else { "semibold" },
                "intent":if self.undo { "Restore the original label weight" } else { INTENT }
            });
        }
        reply
    }

    pub(in crate::launch::agent) fn observe(
        &mut self,
        ws: &Workspace,
        offer: &mut Option<Offer>,
        history: &mut Option<properties::History>,
    ) -> Value {
        if self.controller.stage() != ReviewStage::Written {
            return self.receipt();
        }
        let revision = match ws.component_revision(self.grant.owner, self.grant) {
            Ok(revision) => revision,
            // A sleeping or dirty view can still settle on the next draw.
            Err(moonframe_core::CaptureError::Stale) => return self.receipt(),
            Err(_) => {
                self.controller.load_failed();
                self.state = "load_failed";
                *offer = None;
                return self.receipt();
            },
        };
        if revision == self.revision {
            return self.receipt();
        }
        // A user update can advance the revision before the watcher reload.
        // Do not spend the one-shot loaded() check on the old VM.
        if self
            .visual
            .as_deref()
            .or_else(|| offer.as_ref().map(|o| &o.patch))
            .is_some_and(|p| baseline(ws, self.grant, &revision, &self.source, p))
        {
            return self.receipt();
        }
        let correct = LabelSource::from_workspace(ws, self.grant.owner)
            .is_ok_and(|source| source == self.source)
            && ws
                .query_action(self.grant.owner, READ_SCOPE, &self.target)
                .is_ok()
            && ws
                .slot(self.grant.owner)
                .and_then(|s| s.view())
                .is_some_and(|n| self.edit.matches(n, &self.target, !self.undo));
        if !correct {
            self.controller.load_failed();
            self.state = "load_failed";
            *offer = None;
            return self.receipt();
        }
        match self.controller.loaded(ws) {
            Ok(inverse) => {
                self.state = "loaded";
                self.loaded = Some(revision.clone());
                if let Some(patch) = &self.visual {
                    properties::loaded(history, self, patch.clone());
                    return self.receipt();
                }
                *offer = inverse.map(|patch| Offer {
                    generation: pick_generation(),
                    owner: self.grant.owner,
                    source: self.source.clone(),
                    target: self.target.clone(),
                    revision,
                    patch,
                });
            },
            Err(_) => {
                self.state = "load_failed";
                *offer = None;
            },
        }
        self.receipt()
    }
}
