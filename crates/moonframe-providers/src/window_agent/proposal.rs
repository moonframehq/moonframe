//! One private review per pick. The public peer chooses a style token.
//! Only the trusted host sees the patch and can retain it after review.
//! Independently authored local edits use the separate host-only module review.
// keep-sorted start
pub mod layout;
pub mod module;
pub mod patch;
pub mod prefix;
pub mod site;
pub mod threshold;
// keep-sorted end
use {
    crate::window_agent::{
        State, WindowAgent, error,
        transport::{Endpoint, Replay},
    },
    moonframe_core::{CaptureGrant, ComponentCapture, Node, SemanticAction, Weight, Workspace},
    serde_json::{Value, json},
    std::sync::mpsc::{self, Receiver, SyncSender},
};

const CHANGES: &[(&str, Weight)] = &[
    ("hint_semibold", Weight::Semibold),
    ("hint_bold", Weight::Bold),
];

struct Offer {
    target: SemanticAction,
    before: String,
    offset: usize,
    hint: String,
    reviews: SyncSender<HintReview>,
    wake: Box<dyn FnOnce() + Send>,
}

pub(super) struct Proposals {
    offer: Option<Offer>,
    pending: Option<Receiver<Approval>>,
}

/// Host-only, single-use review. Do not forward the sources to the peer.
/// Dropping this value rejects the proposal.
pub struct HintReview {
    target: SemanticAction,
    change: &'static str,
    patch: ApprovedPatch,
    approve: SyncSender<Approval>,
    wake: Box<dyn FnOnce() + Send>,
}

/// A retained in-memory source transformation for the trusted host.
/// It confers no filesystem authority and survives the window session.
pub struct ApprovedPatch {
    owner: String,
    source: Option<std::path::PathBuf>,
    before: String,
    after: String,
}

type Outcome = Result<ApprovedPatch, &'static str>;

struct Approval {
    patch: Option<ApprovedPatch>,
    outcome: SyncSender<Outcome>,
}

impl Drop for Approval {
    fn drop(&mut self) {
        // Closing the window or releasing a pick drops queued decisions.
        if self.patch.is_some() {
            let _ = self.outcome.try_send(Err("revoked"));
        }
    }
}

impl HintReview {
    pub fn owner(&self) -> &str {
        &self.patch.owner
    }

    pub fn target(&self) -> &SemanticAction {
        &self.target
    }

    pub fn change(&self) -> &'static str {
        self.change
    }

    pub fn before(&self) -> &str {
        &self.patch.before
    }

    pub fn after(&self) -> &str {
        &self.patch.after
    }

    pub fn reject(self) {}

    /// Approve these exact bytes against a fresh host-supplied baseline.
    /// The window checks the original pick and draw on wake. Only wait for
    /// the result off the UI thread, or use try_recv after the window turn.
    pub fn approve(self, current_source: &str) -> Receiver<Outcome> {
        let (outcome, result) = mpsc::sync_channel(1);
        if current_source != self.patch.before {
            let _ = outcome.try_send(Err("conflict"));
        } else if self
            .approve
            .try_send(Approval {
                patch: Some(self.patch),
                outcome,
            })
            .is_ok()
        {
            (self.wake)();
        }
        result
    }
}

impl ApprovedPatch {
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    pub(crate) fn source(&self) -> Option<&std::path::Path> {
        self.source.as_deref()
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// Recheck all the original bytes, even outside the changed line.
    /// Returns candidate contents only. For a disposable project, pass
    /// the retained patch to [`crate::source_files::commit_reviewed`]
    /// to check the file again at publication.
    pub fn apply_to(&self, current_source: &str) -> Result<String, &'static str> {
        if current_source != self.before {
            return Err("conflict");
        }
        Ok(self.after.clone())
    }
}

impl WindowAgent {
    /// Before installation, designate one trusted module, disabled action
    /// and unique literal hint. Also grant discovery and inspection separately.
    /// The receiver is private to the host, never the agent's JSON connection.
    /// A bad anchor or late configuration returns a disconnected receiver.
    #[must_use]
    pub fn with_hint_proposals(
        mut self,
        source: impl Into<String>,
        hint: &str,
        target: SemanticAction,
    ) -> (Self, Receiver<HintReview>) {
        let (reviews, receiver) = mpsc::sync_channel(1);
        if matches!(*self.state.borrow(), State::New) {
            self.proposals = None;
            let before = source.into();
            if let Some(offset) = hint_offset(&before, hint) {
                let offer = Offer {
                    target,
                    before,
                    offset,
                    hint: hint.into(),
                    reviews,
                    wake: Box::new(self.endpoint.review_wake()),
                };
                self.proposals = Some(Box::new(Proposals {
                    offer: Some(offer),
                    pending: None,
                }));
            }
        }
        (self, receiver)
    }
}

// Deliberately accept only the simple, one-line, double-quoted form.
// Insert after the first argument. No client bytes become Luau.
fn hint_offset(source: &str, hint: &str) -> Option<usize> {
    if hint.is_empty() || hint.contains(['"', '\\']) || hint.chars().any(char::is_control) {
        return None;
    }
    let anchor = format!("ui.text {{ \"{hint}\",");
    let mut matches = source.match_indices(&anchor);
    let (start, _) = matches.next()?;
    let (prefix, line) = source.split_at_checked(start)?;
    let line = line.lines().next()?;
    if matches.next().is_some()
        || !prefix.rsplit('\n').next()?.trim().is_empty()
        || !line.trim_end().ends_with("},")
        || line.contains("weight")
    {
        return None;
    }
    Some(start + anchor.len())
}

// Core checks the whole tree and counts style changes. Also establish
// that the single change is the requested weight on the named hint.
// These are the only container types the presentation checker traverses.
fn changed_hint(old: &Node, new: &Node, hint: &str, weight: Weight) -> bool {
    let (old, new) = match (old, new) {
        (Node::Text(a), Node::Text(b)) => {
            return a.text == hint && a.weight.is_none() && b.weight == Some(weight);
        },
        (Node::Stack(a), Node::Stack(b)) => (&a.children, &b.children),
        (Node::List(a), Node::List(b)) => (&a.rows, &b.rows),
        _ => return false,
    };
    old.iter()
        .zip(new)
        .any(|(a, b)| changed_hint(a, b, hint, weight))
}

impl Proposals {
    pub(super) fn offers(&self, target: &SemanticAction, report: &Value) -> bool {
        self.offer
            .as_ref()
            .is_some_and(|offer| &offer.target == target)
            && report["declared"]["action"]["enabled"] == false
            && report["declared"]["action"]["reason"].is_string()
    }

    pub(super) fn describe(report: &mut Value) {
        let changes: Vec<_> = CHANGES.iter().map(|(name, _)| name).collect();
        report["proposal"] = json!({"changes":changes});
    }

    pub(super) fn propose(
        &mut self,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
        saved: &ComponentCapture,
        change: &str,
        replay: Replay,
    ) -> Value {
        let Some(&(name, weight)) = CHANGES.iter().find(|(name, _)| *name == change) else {
            return error("unsupported");
        };
        let baseline = match replay {
            Replay::Prepare(worker) => {
                return match saved.prepare_edit_replay(ws, grant) {
                    Ok(job) => match worker.try_send(job) {
                        Ok(()) => Value::Null,
                        Err(_) => error("replay"),
                    },
                    Err(reason) => error(reason.code()),
                };
            },
            Replay::Finish(result) => Some(*result),
            Replay::Inline => None,
        };
        // Spend the grant even if the candidate cannot reproduce the draw.
        let Some(offer) = self.offer.take() else {
            return error("denied");
        };
        let Some((left, right)) = offer.before.split_at_checked(offer.offset) else {
            return error("unsupported");
        };
        let after = format!("{left} weight = \"{}\",{right}", weight.name());
        let preview = match baseline {
            None => saved.preview_presentation(ws, grant, &offer.before, &after),
            Some(result) => result.and_then(|baseline| {
                baseline.preview_presentation(saved, ws, grant, &offer.before, &after)
            }),
        };
        let preview = match preview {
            Ok(preview) => preview,
            Err(reason) => return error(reason.code()),
        };
        let views = ws
            .slot(grant.owner)
            .and_then(|slot| slot.view())
            .zip(preview.view());
        if preview.changed_styles() != 1
            || preview.changed_layout() != 0
            || preview.changed_texts() != 0
            || !views.is_some_and(|(old, new)| changed_hint(old, new, &offer.hint, weight))
        {
            return error("unsupported");
        }
        let patch = ApprovedPatch {
            owner: grant.owner.into(),
            source: None,
            before: offer.before,
            after,
        };
        let (approve, pending) = mpsc::sync_channel(1);
        let review = HintReview {
            target: offer.target,
            change: name,
            patch,
            approve,
            wake: offer.wake,
        };
        if offer.reviews.try_send(review).is_err() {
            return error("revoked");
        }
        self.pending = Some(pending);
        json!({"proposed":true, "changed_styles":1})
    }

    pub(super) fn finish(
        &mut self,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
        state: &State,
        endpoint: &Endpoint,
    ) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let mut approval = match pending.try_recv() {
            Ok(approval) => approval,
            Err(mpsc::TryRecvError::Empty) => {
                self.pending = Some(pending);
                return;
            },
            Err(mpsc::TryRecvError::Disconnected) => return,
        };
        let State::Ready(saved) = state else {
            return;
        };
        if endpoint.disconnected() {
            return;
        }
        let patch = approval.patch.take().ok_or("revoked");
        let result = match saved.check_owner(ws, grant) {
            Err(reason) => Err(reason.code()),
            Ok(())
                if ws.component_revision(grant.owner, grant).as_deref() == Ok(saved.revision()) =>
            {
                patch
            },
            Ok(()) => Err("stale"),
        };
        let _ = approval.outcome.try_send(result);
    }
}
