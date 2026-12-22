//! Keep the original draws on the window. Only immutable data, isolated
//! Luau VMs and tree comparison belong on the replay worker.
use {
    crate::window_agent::{
        Loaded,
        outcome::Written,
        proposal::{
            ApprovedPatch,
            module::ModuleReview,
            threshold::{Change, ThresholdEdit, ThresholdUndo},
        },
    },
    moonframe_core::{
        CaptureError, CaptureGrant, ComponentCapture, ComponentReplay, Node, Workspace,
    },
    std::sync::Arc,
};

type Draw<'a> = (ComponentCapture, CaptureGrant<'a>);

pub struct PendingThreshold<'a> {
    edit: ThresholdEdit,
    draws: Vec<Draw<'a>>,
    ticket: Arc<()>,
}

pub struct ThresholdJob {
    ticket: Arc<()>,
    change: Arc<Change>,
    undo: bool,
    replay: ComponentReplay,
}

pub struct CheckedThreshold {
    ticket: Arc<()>,
    view: Node,
}

pub struct ThresholdPreview<'a> {
    pending: PendingThreshold<'a>,
    view: Node,
}

pub struct WrittenThreshold {
    pub(super) edit: ThresholdEdit,
    pub(super) report: Written,
}

impl ThresholdEdit {
    fn captures<'a>(
        &self,
        ws: &Workspace,
        grants: &[CaptureGrant<'a>],
        loaded: bool,
        mut picked: Option<ComponentCapture>,
    ) -> Result<Vec<Draw<'a>>, CaptureError> {
        ws.check_module_owners(self.name(), self.owner())?;
        let mut draws = Vec::new();
        let mounts = (self.owner() != self.name()).then_some(self.owner());
        for owner in std::iter::once(self.name()).chain(mounts) {
            let mut allowed = grants.iter().filter(|g| g.owner == owner);
            let grant = *allowed.next().ok_or(CaptureError::Denied)?;
            if allowed.next().is_some() {
                return Err(CaptureError::Denied);
            }
            let revision = ws.component_revision(owner, grant)?;
            if owner == self.owner() && (revision == self.revision) == loaded {
                return Err(CaptureError::Stale);
            }
            let draw = if owner == self.owner()
                && let Some(saved) = picked.take()
            {
                saved
            } else {
                ws.capture_component(owner, &revision, grant)?
            };
            let source = if loaded {
                self.after()
            } else {
                self.before()
            };
            if draw.checked_module_path(ws, grant, self.name(), source)? != self.change.path {
                return Err(CaptureError::Stale);
            }
            draws.push((draw, grant));
        }
        Ok(draws)
    }

    /// Supply independent grants for the base module and the picked mount.
    /// This snapshots the current draws without executing candidate code.
    pub fn prepare<'a>(
        &'a self,
        ws: &Workspace,
        grants: &[CaptureGrant<'a>],
    ) -> Result<(PendingThreshold<'a>, ThresholdJob), CaptureError> {
        self.freeze(ws, grants, None)
    }

    pub(super) fn freeze<'a>(
        &self,
        ws: &Workspace,
        grants: &[CaptureGrant<'a>],
        picked: Option<ComponentCapture>,
    ) -> Result<(PendingThreshold<'a>, ThresholdJob), CaptureError> {
        let draws = self.captures(ws, grants, false, picked)?;
        let evidence: Vec<_> = draws.iter().map(|(draw, grant)| (draw, *grant)).collect();
        let replay = ws.prepare_threshold_change(
            self.name(),
            self.before(),
            self.after(),
            self.change.values(self.undo),
            &evidence,
        )?;
        let ticket = Arc::new(());
        Ok((
            PendingThreshold {
                edit: ThresholdEdit {
                    change: self.change.clone(),
                    revision: self.revision.clone(),
                    undo: self.undo,
                    reporter: None,
                },
                draws,
                ticket: ticket.clone(),
            },
            ThresholdJob {
                ticket,
                change: self.change.clone(),
                undo: self.undo,
                replay,
            },
        ))
    }

    pub(in crate::window_agent) fn verify_loaded(
        &self,
        ws: &Workspace,
        grants: &[CaptureGrant<'_>],
    ) -> Result<String, CaptureError> {
        let draws = self.captures(ws, grants, true, None)?;
        let (picked, _) = draws.last().ok_or(CaptureError::Missing)?;
        Ok(picked.revision().into())
    }
}

impl ThresholdJob {
    /// Worker-only comparison at a neighboring width. The same row and
    /// allowed delta must survive. A sample confers no approval authority.
    pub fn sample_width(&self, prop: &str, width: u32) -> Result<(Node, Node), CaptureError> {
        let (old, new) = self.replay.sample_threshold(prop, width)?;
        self.change.validate(&mut old.clone(), &new, self.undo)?;
        Ok((old, new))
    }

    pub fn run(self) -> Result<CheckedThreshold, CaptureError> {
        let mut pairs = self.replay.run()?;
        let (mut original, view) = pairs.pop().ok_or(CaptureError::Missing)?;
        // The unmounted base must retain its entire view.
        if pairs.iter().any(|(old, new)| old != new) {
            return Err(CaptureError::Unsupported);
        }
        self.change.validate(&mut original, &view, self.undo)?;
        Ok(CheckedThreshold {
            ticket: self.ticket,
            view,
        })
    }
}

impl<'a> PendingThreshold<'a> {
    pub fn finish(self, checked: CheckedThreshold) -> Result<ThresholdPreview<'a>, CaptureError> {
        if !Arc::ptr_eq(&self.ticket, &checked.ticket) {
            return Err(CaptureError::Stale);
        }
        Ok(ThresholdPreview {
            pending: self,
            view: checked.view,
        })
    }
}

impl ThresholdPreview<'_> {
    pub fn view(&self) -> &Node {
        &self.view
    }

    pub(in crate::window_agent) fn before(&self) -> &str {
        self.pending.edit.before()
    }

    pub(in crate::window_agent) fn reload_check(&self) -> ThresholdEdit {
        ThresholdEdit {
            change: self.pending.edit.change.clone(),
            revision: self.pending.edit.revision.clone(),
            undo: self.pending.edit.undo,
            reporter: None,
        }
    }

    pub(in crate::window_agent) fn recheck(&self, ws: &Workspace) -> Result<(), CaptureError> {
        let edit = &self.pending.edit;
        ws.check_module_owners(edit.name(), edit.owner())?;
        for (draw, grant) in &self.pending.draws {
            if draw.checked_module_path(ws, *grant, edit.name(), edit.before())? != edit.change.path
            {
                return Err(CaptureError::Stale);
            }
        }
        Ok(())
    }

    /// Host explicitly approves the whole module against a fresh disk
    /// baseline. The resulting patch still requires commit_reviewed.
    pub fn approve(
        self,
        ws: &Workspace,
        current_source: &str,
    ) -> Result<(ApprovedPatch, Option<ThresholdUndo>), CaptureError> {
        let edit = self.pending.edit;
        ws.check_module_owners(edit.name(), edit.owner())?;
        let (picked, peers) = self
            .pending
            .draws
            .split_last()
            .ok_or(CaptureError::Missing)?;
        for (draw, grant) in peers {
            if draw.checked_module_path(ws, *grant, edit.name(), edit.before())? != edit.change.path
            {
                return Err(CaptureError::Stale);
            }
        }
        let patch = ModuleReview::new(&picked.0, edit.name(), edit.before(), edit.after())?
            .approve(ws, picked.1, current_source)?;
        if patch.source.as_ref() != Some(&edit.change.path) {
            return Err(CaptureError::Stale);
        }
        let undo = (!edit.undo).then(|| ThresholdUndo {
            change: edit.change.clone(),
            revision: edit.revision.clone(),
        });
        Ok((patch, undo))
    }
}

impl WrittenThreshold {
    pub fn load_failed(self) {
        self.report.failed();
    }

    /// Verify both real loaded programs before acknowledging the write.
    pub fn loaded(
        self,
        ws: &Workspace,
        grants: &[CaptureGrant<'_>],
    ) -> Result<Loaded, CaptureError> {
        match self.edit.captures(ws, grants, true, None) {
            Ok(draws) => {
                let (picked, _) = draws.last().ok_or(CaptureError::Missing)?;
                Ok(self.report.loaded(picked.revision().into()))
            },
            Err(error) => {
                if let Some(grant) = grants.iter().find(|g| g.owner == self.edit.owner())
                    && let Ok(revision) = ws.component_revision(grant.owner, *grant)
                {
                    self.report.displaced(revision);
                } else {
                    self.report.failed();
                }
                Err(error)
            },
        }
    }
}
