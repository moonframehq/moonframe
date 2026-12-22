//! Adapter plugging a general host-authorized [PatchGrant] (any bounded Luau
//! span, anchor, or property/style edit to a module or shared component) into
//! [ReviewController].

use {
    crate::window_agent::{
        proposal::patch::{
            CheckedPatch, PatchGrant, PatchJob, PatchPreview, PatchTarget, PendingPatch,
        },
        review::{
            ApprovedReview, ReviewAdapter, ReviewCopy, ReviewError, ReviewItem, ReviewSummary,
        },
    },
    moonframe_core::{CaptureError, CaptureGrant, Node, Workspace},
};

/// Worker replay job for [PatchReviewAdapter].
pub struct PatchReviewJob {
    job: PatchJob,
}

/// Opaque worker verification result bound to the pending patch ticket.
pub struct CheckedPatchReview {
    checked: CheckedPatch,
}

/// Host-only passive preview workspaces for every checked consumer.
pub struct PatchReviewPreview {
    pub views: Vec<(&'static str, Workspace)>,
    pub changed_consumers: usize,
}

impl PatchReviewJob {
    /// Parse, compile, and strictly evaluate the candidate Luau off the UI
    /// thread across every consumer, running `check(index, old, new)` before
    /// projecting passive inert views.
    pub fn run_inert(
        self,
        check: impl FnMut(usize, Node, &Node) -> Result<(), CaptureError>,
    ) -> Result<CheckedPatchReview, ReviewError> {
        let checked = self.job.run_inert(check)?;
        Ok(CheckedPatchReview { checked })
    }
}

struct ReloadCheck {
    grant: PatchGrant,
    picked: Option<&'static str>,
    revisions: Vec<(CaptureGrant<'static>, String)>,
}

enum State {
    Ready {
        grant: PatchGrant,
        grants: Vec<CaptureGrant<'static>>,
        subtree: Option<String>,
    },
    Checking(PendingPatch),
    Preview(Box<PatchPreview>),
    Approved(ReloadCheck),
    Written(ReloadCheck),
    Closed,
}

/// Generic host adapter for general safe Luau patches (`PatchGrant`) on either
/// a workspace module (`mods/<name>/main.luau`) or a shared component
/// (`components/<name>.luau`).
pub struct PatchReviewAdapter {
    copy: ReviewCopy,
    consumer_labels: Vec<String>,
    state: State,
}

impl PatchReviewAdapter {
    pub fn new(grant: PatchGrant, grants: Vec<CaptureGrant<'static>>, copy: ReviewCopy) -> Self {
        Self {
            copy,
            consumer_labels: Vec::new(),
            state: State::Ready {
                grant,
                grants,
                subtree: None,
            },
        }
    }

    /// Restrict inert preview workspaces to one uniquely keyed stack per consumer.
    #[must_use]
    pub fn with_inert_subtree(mut self, key: impl Into<String>) -> Self {
        if let State::Ready { subtree, .. } = &mut self.state {
            *subtree = Some(key.into());
        }
        self
    }

    /// Supply public host-authored labels for each consumer in capture order.
    #[must_use]
    pub fn with_consumer_labels(mut self, labels: Vec<String>) -> Self {
        self.consumer_labels = labels;
        self
    }
}

impl ReviewAdapter for PatchReviewAdapter {
    type Checked = CheckedPatchReview;
    type Inverse = PatchGrant;
    type Job = PatchReviewJob;
    type Preview = PatchReviewPreview;

    fn prepare(&mut self, ws: &Workspace) -> Result<Self::Job, ReviewError> {
        let State::Ready {
            grant,
            grants,
            subtree,
        } = std::mem::replace(&mut self.state, State::Closed)
        else {
            return Err(ReviewError::Denied);
        };
        let (pending, job) = grant.prepare(ws, &grants, subtree.as_deref())?;
        self.state = State::Checking(pending);
        Ok(PatchReviewJob { job })
    }

    fn finish(
        &mut self,
        ws: &Workspace,
        checked: Self::Checked,
    ) -> Result<(ReviewSummary, Self::Preview), ReviewError> {
        let State::Checking(pending) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        let mut preview = pending.finish(ws, checked.checked)?;
        let views = preview.take_all_inert_workspaces(ws)?;
        let changed_flags = preview.changed_flags().to_vec();
        let changed_consumers = changed_flags.iter().filter(|&&changed| changed).count();
        let items: Vec<ReviewItem> = views
            .iter()
            .enumerate()
            .map(|(index, _)| {
                let label = self
                    .consumer_labels
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("View {}", index + 1));
                let changed = changed_flags.get(index).copied().unwrap_or(false);
                ReviewItem {
                    label,
                    detail: self.copy.detail_for(changed).to_owned(),
                }
            })
            .collect();
        let grant = preview.grant();
        let undo = grant.is_undo();
        let action = if undo {
            "undo"
        } else {
            "change"
        };
        let message = if undo {
            format!("Restore {}: {}.", self.copy.subject, grant.description())
        } else {
            format!("Update {}: {}.", self.copy.subject, grant.description())
        };
        let summary = ReviewSummary {
            title: format!("Review {action}"),
            message,
            items_title: self.copy.items_title.clone(),
            items,
            approve_label: format!("Approve {action}"),
            cancel_label: "Reject".into(),
            detail: self.copy.note.clone(),
            undo,
            feature: grant.feature().to_owned(),
            from: 0,
            to: 0,
        };
        self.state = State::Preview(Box::new(preview));
        Ok((summary, PatchReviewPreview {
            views,
            changed_consumers,
        }))
    }

    fn reject(&mut self) {
        self.state = State::Closed;
    }

    fn approve(
        &mut self,
        ws: &Workspace,
        current_source: &str,
    ) -> Result<ApprovedReview, ReviewError> {
        let State::Preview(preview) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        if current_source != preview.grant().before() {
            return Err(ReviewError::Conflict);
        }
        let check = ReloadCheck {
            grant: preview.grant().clone(),
            picked: preview.picked_owner(),
            revisions: preview.consumer_revisions(),
        };
        let publish_owner = check.grant.publish_owner();
        let undo = check.grant.is_undo();
        let patch = preview.approve(ws, current_source)?;
        self.state = State::Approved(check);
        Ok(ApprovedReview::new(patch, publish_owner, undo))
    }

    fn written(&mut self) -> Result<(), ReviewError> {
        let State::Approved(check) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        self.state = State::Written(check);
        Ok(())
    }

    fn load_failed(&mut self) {
        self.state = State::Closed;
    }

    fn loaded(&mut self, ws: &Workspace) -> Result<Option<Self::Inverse>, ReviewError> {
        let State::Written(check) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        let mut draws = Vec::with_capacity(check.revisions.len());
        for (grant, old_rev) in &check.revisions {
            let new_rev = ws.component_revision(grant.owner, *grant)?;
            if &new_rev == old_rev {
                return Err(ReviewError::Stale);
            }
            let draw = ws.capture_component(grant.owner, &new_rev, *grant)?;
            draws.push((draw, *grant));
        }
        match check.grant.target() {
            PatchTarget::Component { name } => {
                let evidence: Vec<_> = draws.iter().map(|(draw, grant)| (draw, *grant)).collect();
                ws.checked_component_path(name, check.grant.after(), &evidence)?;
            },
            PatchTarget::Module { name } => {
                let picked = check.picked.ok_or(ReviewError::Missing)?;
                ws.check_module_owners(name, picked)?;
                for (draw, grant) in &draws {
                    draw.checked_module_path(ws, *grant, name, check.grant.after())?;
                }
            },
        }
        if check.grant.is_undo() {
            return Ok(None);
        }
        Ok(Some(check.grant.inverse()?))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::*,
        crate::{
            source_files::CommitError,
            window_agent::{
                proposal::patch::{PatchOp, PatchTarget},
                review::{ReviewController, ReviewStage},
            },
        },
        moonframe_core::{Data, SHELL},
        std::{fs, path::Path, thread, time::Duration},
        tempfile::TempDir,
    };

    const REVIEWED_WRITES: bool = cfg!(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows"
    ));
    const WAIT: Duration = Duration::from_secs(5);

    const MOD_SRC: &str = r#"return mod {
    styles = {
        [".card"] = { padding = { 4, 8 }, radius = 6, gap = 4 },
    },
    init = function(previous)
        return previous or { count = 0, note = "draft-initial" }
    end,
    update = function(state, msg)
        if type(msg) == "table" and msg.bump then
            state.count += 1
            state.note = msg.note or state.note
            return state
        end
    end,
    view = function(state)
        return ui.column {
            class = "card",
            gap = "small",
            ui.text { "Status header", size = "small" },
            ui.text { state.note },
            ui.text { tostring(state.count) },
        }
    end,
}"#;

    const COMPONENT_SRC: &str = r#"return component {
    build = function(props)
        return ui.row {
            gap = "small",
            ui.badge { text = if props and props.tag then props.tag else "Info", tone = "muted" },
            ui.text { if props and props.title then props.title else "Untitled", size = "small" },
        }
    end,
}"#;

    fn mod_project() -> (TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("mods/card")).unwrap();
        fs::write(root.join("mods/card/main.luau"), MOD_SRC).unwrap();
        fs::write(
            root.join("main.luau"),
            r#"return mod {
                view = function()
                    return ui.row {
                        ui.mount "card",
                        ui.mount { "card", id = "detail" },
                    }
                end,
            }"#,
        )
        .unwrap();
        let ws = Workspace::open(root.as_path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        (dir, ws)
    }

    fn component_project() -> (TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("components")).unwrap();
        fs::create_dir_all(root.join("mods/alpha")).unwrap();
        fs::create_dir_all(root.join("mods/beta")).unwrap();
        fs::write(root.join("components/chip.luau"), COMPONENT_SRC).unwrap();
        fs::write(
            root.join("mods/alpha/main.luau"),
            r#"local chip = use "chip"
return mod {
    init = function(prev) return prev or { draft = "alpha-note" } end,
    update = function(state, msg)
        if type(msg) == "table" and msg.draft then state.draft = msg.draft return state end
    end,
    view = function(state, app)
        return ui.column {
            chip { tag = "Alpha", title = app.alpha or "Default A" },
            ui.text { state.draft },
        }
    end,
}"#,
        )
        .unwrap();
        fs::write(
            root.join("mods/beta/main.luau"),
            r#"local chip = use "chip"
return mod {
    view = function(_, app)
        return chip { tag = "Beta", title = app.beta or "Default B" }
    end,
}"#,
        )
        .unwrap();
        fs::write(
            root.join("main.luau"),
            r#"return mod { view = function() return ui.row { ui.mount "alpha", ui.mount "beta" } end }"#,
        )
        .unwrap();
        let mut ws = Workspace::open(root.as_path(), false);
        ws.set_host("alpha", Data::from("private-alpha-title"));
        ws.set_host("beta", Data::from("private-beta-title"));
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        (dir, ws)
    }

    fn verify_confirm_shell(summary: &ReviewSummary, accept: bool) {
        let dir = tempfile::tempdir().unwrap();
        let components = dir.path().join("components");
        fs::create_dir(&components).unwrap();
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/components");
        for file in ["confirm.luau", "dialog.luau"] {
            fs::copy(app.join(file), components.join(file)).unwrap();
        }
        fs::write(
            dir.path().join("main.luau"),
            ReviewSummary::review_shell_luau(),
        )
        .unwrap();
        let mut ws = Workspace::open(dir.path(), false);
        ws.set_host("review", summary.to_data());
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let rendered = format!("{:?}", ws.shell().view().unwrap());
        assert!(rendered.contains(&summary.title));
        assert!(rendered.contains(&summary.message));
        for secret in ["private-alpha", "private-beta", "draft-initial", "mods/"] {
            assert!(!rendered.contains(secret), "leaked secret {secret}");
        }
        ws.send(
            SHELL,
            SHELL,
            Data::from(if accept {
                "confirm"
            } else {
                "cancel"
            }),
        );
        assert_eq!(ReviewSummary::decision(&ws), Some(accept));
    }

    fn copy(subject: &str) -> ReviewCopy {
        ReviewCopy::new(subject, "Checked views", "Updated", "Checked")
            .with_note("Previewed in isolated workspaces.")
    }

    #[test]
    fn module_property_patch_reject_conflict_stale_syntax_apply_and_selective_undo() {
        let (dir, mut ws) = mod_project();
        let file = dir.path().join("mods/card/main.luau");
        let grants = vec![
            CaptureGrant {
                owner: "card",
                inputs: &[],
            },
            CaptureGrant {
                owner: "card#detail",
                inputs: &[],
            },
        ];

        // 1. Syntax-error candidate is rejected during isolated worker replay with 0 writes.
        let broken = PatchGrant::new(
            PatchTarget::module("card"),
            MOD_SRC,
            PatchOp::Anchor {
                anchor: r#"gap = "small""#.into(),
                replacement: "gap = ??? invalid luau".into(),
            },
            "layout_gap",
            "Broken syntax test",
        )
        .unwrap();
        let mut bad_ctrl = ReviewController::new(PatchReviewAdapter::new(
            broken,
            grants.clone(),
            copy("card"),
        ));
        let bad_job = bad_ctrl.prepare(&ws).unwrap();
        let bad_res = thread::spawn(move || bad_job.run_inert(|_, _, _| Ok(())))
            .join()
            .unwrap();
        assert!(bad_res.is_err());
        bad_ctrl.reject();
        assert_eq!(bad_ctrl.stage(), ReviewStage::Closed);
        assert_eq!(fs::read_to_string(&file).unwrap(), MOD_SRC);

        // Build a valid general property edit (changing text weight + gap in one mod).
        let grant = PatchGrant::new(
            PatchTarget::module("card"),
            MOD_SRC,
            PatchOp::Property {
                anchor: r#"ui.text { "Status header""#.into(),
                property: "weight".into(),
                value: r#""semibold""#.into(),
            },
            "header_weight",
            "Emphasize status header with semibold weight",
        )
        .unwrap();

        // 2. Reject leaves disk untouched and closes the controller.
        let mut reject_ctrl = ReviewController::new(PatchReviewAdapter::new(
            grant.clone(),
            grants.clone(),
            copy("card header"),
        ));
        let job = reject_ctrl.prepare(&ws).unwrap();
        let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
            .join()
            .unwrap()
            .unwrap();
        let (summary, preview) = reject_ctrl.finish(&ws, checked).unwrap();
        assert_eq!(preview.views.len(), 2);
        assert_eq!(preview.changed_consumers, 2);
        verify_confirm_shell(summary, false);
        reject_ctrl.reject();
        assert_eq!(reject_ctrl.stage(), ReviewStage::Closed);
        assert_eq!(
            reject_ctrl.approve(&ws, MOD_SRC).err(),
            Some(ReviewError::Denied)
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), MOD_SRC);

        // 3. Disk byte drift returns ReviewError::Conflict with 0 writes.
        let mut conflict_ctrl = ReviewController::new(PatchReviewAdapter::new(
            grant.clone(),
            grants.clone(),
            copy("card header"),
        ));
        let job = conflict_ctrl.prepare(&ws).unwrap();
        let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
            .join()
            .unwrap()
            .unwrap();
        conflict_ctrl.finish(&ws, checked).unwrap();
        assert_eq!(
            conflict_ctrl
                .approve(&ws, &format!("{MOD_SRC}\n-- drifted"))
                .err(),
            Some(ReviewError::Conflict)
        );
        assert_eq!(conflict_ctrl.stage(), ReviewStage::Closed);
        assert_eq!(fs::read_to_string(&file).unwrap(), MOD_SRC);

        // 4. Peer revision drift returns ReviewError::Stale with 0 writes.
        let mut stale_ctrl = ReviewController::new(PatchReviewAdapter::new(
            grant.clone(),
            grants.clone(),
            copy("card header"),
        ));
        let job = stale_ctrl.prepare(&ws).unwrap();
        let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
            .join()
            .unwrap()
            .unwrap();
        stale_ctrl.finish(&ws, checked).unwrap();
        ws.send(
            "card#detail",
            "card#detail",
            Data::map([("bump", Data::Bool(true))]),
        );
        assert_eq!(
            stale_ctrl.approve(&ws, MOD_SRC).err(),
            Some(ReviewError::Stale)
        );
        assert_eq!(stale_ctrl.stage(), ReviewStage::Closed);
        assert_eq!(fs::read_to_string(&file).unwrap(), MOD_SRC);

        // 5. Approve -> commit -> reload -> single-use inverse grant -> selective undo preserving live state.
        let mut apply_ctrl = ReviewController::new(
            PatchReviewAdapter::new(grant.clone(), grants.clone(), copy("card header"))
                .with_consumer_labels(vec!["Sidebar card".into(), "Detail card".into()]),
        );
        let job = apply_ctrl.prepare(&ws).unwrap();
        let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
            .join()
            .unwrap()
            .unwrap();
        let (summary, _preview) = apply_ctrl.finish(&ws, checked).unwrap();
        assert_eq!(summary.items[0].label, "Sidebar card");
        assert_eq!(summary.items[1].label, "Detail card");
        verify_confirm_shell(summary, true);
        let approved = apply_ctrl.approve(&ws, MOD_SRC).unwrap();
        let receipt = approved
            .commit(dir.path().canonicalize().unwrap(), || {})
            .unwrap();
        let outcome = receipt.recv_timeout(WAIT).unwrap();
        if !REVIEWED_WRITES {
            assert_eq!(outcome, Err(CommitError::Unsupported));
            return;
        }
        assert_eq!(outcome, Ok(()));
        apply_ctrl.written().unwrap();
        ws.reload();
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let inverse = apply_ctrl.loaded(&ws).unwrap().expect("inverse PatchGrant");
        assert!(inverse.is_undo());
        assert_eq!(fs::read_to_string(&file).unwrap(), grant.after());

        // User keeps working after apply: mutate live state in card#detail.
        ws.send(
            "card#detail",
            "card#detail",
            Data::map([
                ("bump", Data::Bool(true)),
                ("note", Data::from("user-work-after-apply")),
            ]),
        );
        assert!(
            format!("{:?}", ws.slot("card#detail").unwrap().view().unwrap())
                .contains("user-work-after-apply")
        );

        // Selective undo restores exact baseline bytes while preserving live state.
        let mut undo_ctrl = ReviewController::new(PatchReviewAdapter::new(
            inverse,
            grants,
            copy("card header"),
        ));
        let job = undo_ctrl.prepare(&ws).unwrap();
        let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
            .join()
            .unwrap()
            .unwrap();
        let (summary, _) = undo_ctrl.finish(&ws, checked).unwrap();
        assert!(summary.undo);
        let current = fs::read_to_string(&file).unwrap();
        let approved = undo_ctrl.approve(&ws, &current).unwrap();
        assert!(approved.is_undo());
        let receipt = approved
            .commit(dir.path().canonicalize().unwrap(), || {})
            .unwrap();
        assert_eq!(receipt.recv_timeout(WAIT).unwrap(), Ok(()));
        undo_ctrl.written().unwrap();
        ws.reload();
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        assert!(undo_ctrl.loaded(&ws).unwrap().is_none());
        assert_eq!(fs::read_to_string(&file).unwrap(), MOD_SRC);
        // Live user work after apply survived reload + selective undo!
        let live = format!("{:?}", ws.slot("card#detail").unwrap().view().unwrap());
        assert!(live.contains("user-work-after-apply"), "{live}");
    }

    #[test]
    fn shared_component_property_patch_previews_all_consumers_and_undoes_selectively() {
        let (dir, mut ws) = component_project();
        let file = dir.path().join("components/chip.luau");
        let grants = vec![
            CaptureGrant {
                owner: "alpha",
                inputs: &["alpha"],
            },
            CaptureGrant {
                owner: "beta",
                inputs: &["beta"],
            },
        ];
        let grant = PatchGrant::new(
            PatchTarget::component("chip"),
            COMPONENT_SRC,
            PatchOp::Property {
                anchor: "ui.badge {".into(),
                property: "tone".into(),
                value: r#""accent""#.into(),
            },
            "badge_tone",
            "Highlight shared chip badge with accent tone",
        )
        .unwrap();

        // Peer drift on second consumer invalidates approval.
        let mut stale_ctrl = ReviewController::new(PatchReviewAdapter::new(
            grant.clone(),
            grants.clone(),
            copy("chip badge"),
        ));
        let job = stale_ctrl.prepare(&ws).unwrap();
        let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
            .join()
            .unwrap()
            .unwrap();
        let (summary, preview) = stale_ctrl.finish(&ws, checked).unwrap();
        assert_eq!(preview.views.len(), 2);
        assert_eq!(preview.changed_consumers, 2);
        verify_confirm_shell(summary, true);
        ws.set_host("beta", Data::from("private-beta-changed"));
        assert_eq!(
            stale_ctrl.approve(&ws, COMPONENT_SRC).err(),
            Some(ReviewError::Stale)
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), COMPONENT_SRC);

        // Fresh review approves, commits, reloads, preserves alpha's live draft through selective undo.
        let mut apply_ctrl = ReviewController::new(PatchReviewAdapter::new(
            grant.clone(),
            grants.clone(),
            copy("chip badge"),
        ));
        let job = apply_ctrl.prepare(&ws).unwrap();
        let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
            .join()
            .unwrap()
            .unwrap();
        apply_ctrl.finish(&ws, checked).unwrap();
        let approved = apply_ctrl.approve(&ws, COMPONENT_SRC).unwrap();
        assert_eq!(approved.publish_owner(), "component:chip");
        let receipt = approved
            .commit(dir.path().canonicalize().unwrap(), || {})
            .unwrap();
        let outcome = receipt.recv_timeout(WAIT).unwrap();
        if !REVIEWED_WRITES {
            assert_eq!(outcome, Err(CommitError::Unsupported));
            return;
        }
        assert_eq!(outcome, Ok(()));
        apply_ctrl.written().unwrap();
        ws.reload();
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let inverse = apply_ctrl.loaded(&ws).unwrap().expect("inverse PatchGrant");

        // User edits alpha's draft after applying the component patch.
        ws.send(
            "alpha",
            "alpha",
            Data::map([("draft", Data::from("post-apply-draft"))]),
        );

        let mut undo_ctrl =
            ReviewController::new(PatchReviewAdapter::new(inverse, grants, copy("chip badge")));
        let job = undo_ctrl.prepare(&ws).unwrap();
        let checked = thread::spawn(move || job.run_inert(|_, _, _| Ok(())))
            .join()
            .unwrap()
            .unwrap();
        undo_ctrl.finish(&ws, checked).unwrap();
        let current = fs::read_to_string(&file).unwrap();
        let approved = undo_ctrl.approve(&ws, &current).unwrap();
        let receipt = approved
            .commit(dir.path().canonicalize().unwrap(), || {})
            .unwrap();
        assert_eq!(receipt.recv_timeout(WAIT).unwrap(), Ok(()));
        undo_ctrl.written().unwrap();
        ws.reload();
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        assert!(undo_ctrl.loaded(&ws).unwrap().is_none());
        assert_eq!(fs::read_to_string(&file).unwrap(), COMPONENT_SRC);
        assert!(
            format!("{:?}", ws.slot("alpha").unwrap().view().unwrap()).contains("post-apply-draft")
        );
    }
}
