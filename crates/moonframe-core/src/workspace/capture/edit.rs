//! Host-approved, one-draw mod replacement. Nothing is routed through the
//! file loader, persistence, topic catch-up or the message queue.

// keep-sorted start
pub(super) mod library;
mod picked;
mod presentation;
mod recovery;
pub(super) mod worker;
// keep-sorted end

use {
    crate::{
        CaptureError, CaptureGrant, ComponentCapture, Data, Error, ListWindow, Node, Slot,
        ViewCause, Workspace,
        module::Module,
        workspace::capture::collect::{MAX_BYTES, check_view_budget},
    },
    std::{collections::BTreeMap, mem, sync::Arc},
};

/// A checked candidate in a private VM. Dropping it cancels the preview.
pub struct EditPreview {
    exchange: Option<Exchange>,
    changes: presentation::Changes,
}

/// Holds the actual displaced VM until undo or release.
pub struct EditUndo {
    revision: String,
    exchange: Option<Exchange>,
}

struct Exchange {
    owner: String,
    lifetime: u64,
    loads: u64,
    presentation: bool,
    revision: String,
    source: Arc<str>,
    lists: BTreeMap<String, ListWindow>,
    module: Module,
    view: Node,
    problems: Vec<Error>,
}

impl ComponentCapture {
    /// Verify the exact loaded source and the current draw before a host
    /// approves an edit to the module backing this instance. This check
    /// grants no write access and runs no candidate code. Keep the
    /// returned source path private to the host.
    pub fn checked_module_path<'a>(
        &self,
        ws: &'a Workspace,
        grant: CaptureGrant<'_>,
        module: &str,
        before: &str,
    ) -> Result<&'a std::path::Path, CaptureError> {
        let slot = self.edit_slot(ws, grant)?;
        let matches = match ws.instances.get(&self.owner).map(|instance| &instance.of) {
            Some(crate::InstanceOf::Mod(name)) => name == module,
            Some(crate::InstanceOf::Component(_)) => false,
            None => self.owner == module && ws.mods.contains_key(module),
        };
        if !matches {
            return Err(CaptureError::Denied);
        }
        if self.source.as_deref() != Some(before) {
            return Err(CaptureError::Stale);
        }
        slot.source().ok_or(CaptureError::Denied)
    }

    /// Stage trusted host source only. A capture grant alone must never
    /// authorize client-supplied code. Both arguments are complete mod text.
    pub fn preview_edit(
        &self,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
        before: &str,
        after: &str,
    ) -> Result<EditPreview, CaptureError> {
        self.stage_edit(ws, grant, before, after, false, false)
    }

    /// Like [`Self::preview_edit`], with explicit host approval for row and
    /// column gaps and text tone and weight in addition to text strings.
    pub fn preview_presentation(
        &self,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
        before: &str,
        after: &str,
    ) -> Result<EditPreview, CaptureError> {
        self.stage_edit(ws, grant, before, after, true, false)
    }

    fn stage_edit(
        &self,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
        before: &str,
        after: &str,
        presentation: bool,
        allow_unchanged: bool,
    ) -> Result<EditPreview, CaptureError> {
        let slot = self.edit_slot(ws, grant)?;
        self.check_sources(before, after)?;
        let baseline = self.replay()?;
        if !baseline.matches {
            return Err(CaptureError::Replay);
        }
        self.stage_candidate(slot, after, baseline.view, presentation, allow_unchanged)
    }

    fn edit_slot<'a>(
        &self,
        ws: &'a Workspace,
        grant: CaptureGrant<'_>,
    ) -> Result<&'a Slot, CaptureError> {
        if self.source.is_none() {
            return Err(CaptureError::Unsupported);
        }
        self.review_slot(ws, grant)
    }

    // Shared-file review can also include stateful component instances.
    // Replacing a mod VM in place still requires an actual mod source.
    pub(super) fn review_slot<'a>(
        &self,
        ws: &'a Workspace,
        grant: CaptureGrant<'_>,
    ) -> Result<&'a Slot, CaptureError> {
        let (slot, _) = ws.capture_slot(&self.owner, grant, Some(self.lifetime))?;
        let live = slot.module.as_ref().ok_or(CaptureError::Missing)?;
        if slot.action_revision(&self.owner) != self.revision
            || slot.lists != self.lists
            || live.capture_source != self.source
            || slot.reads != self.reads
            || slot.strict != self.strict
            || slot.view() != Some(&self.expected)
            || !same_data(live, &self.state, &self.props)?
        {
            return Err(CaptureError::Stale);
        }
        Ok(slot)
    }

    fn check_sources(&self, before: &str, after: &str) -> Result<(), CaptureError> {
        if self.source.as_deref() != Some(before) {
            return Err(CaptureError::Stale);
        }
        if after.len() > MAX_BYTES {
            return Err(CaptureError::Limit);
        }
        if before == after {
            return Err(CaptureError::Unsupported);
        }
        Ok(())
    }

    fn stage_candidate(
        &self,
        slot: &Slot,
        after: &str,
        mut baseline: Node,
        presentation: bool,
        allow_unchanged: bool,
    ) -> Result<EditPreview, CaptureError> {
        let live = slot.module.as_ref().ok_or(CaptureError::Missing)?;
        let source = self.source.as_ref().ok_or(CaptureError::Unsupported)?;
        let mut module = Module::stage(&self.owner, after, &self.state, &self.props, &self.library)
            .map_err(|_| CaptureError::Replay)?;
        if !module.take_pending().is_empty()
            || module.interface() != live.interface()
            || !same_data(&module, &self.state, &self.props)?
        {
            return Err(CaptureError::Unsupported);
        }
        let mut rules = slot.scoped.clone();
        rules.layer(
            &module
                .rules(&self.sheet)
                .map_err(|_| CaptureError::Replay)?,
        );
        let (view, problems, reads) = module
            .render_view(&self.app, &self.sheet, &self.lists, self.strict, None)
            .map_err(|_| CaptureError::Replay)?;
        if problems.iter().any(Error::is_broken) {
            return Err(CaptureError::Replay);
        }
        if reads != self.reads
            || rules != slot.rules
            || !same_data(&module, &self.state, &self.props)?
        {
            return Err(CaptureError::Unsupported);
        }
        check_view_budget(&view)?;
        let changes = presentation::check(&mut baseline, &view, presentation, allow_unchanged)?;
        Ok(EditPreview {
            changes,
            exchange: Some(Exchange {
                owner: self.owner.clone(),
                lifetime: self.lifetime,
                loads: slot.loads,
                presentation,
                revision: self.revision.clone(),
                source: source.clone(),
                lists: self.lists.clone(),
                module,
                view,
                problems,
            }),
        })
    }
}

pub(super) fn same_data(module: &Module, state: &Data, props: &Data) -> Result<bool, CaptureError> {
    Ok(
        module.state().map_err(|_| CaptureError::Unsupported)? == *state
            && module.props().map_err(|_| CaptureError::Unsupported)? == *props,
    )
}

impl Exchange {
    fn swap(&mut self, ws: &mut Workspace, grant: CaptureGrant<'_>) -> Result<(), CaptureError> {
        let (slot, _) = ws.capture_slot(&self.owner, grant, Some(self.lifetime))?;
        let live = slot.module.as_ref().ok_or(CaptureError::Missing)?;
        // An in-memory VM swap bypasses the checked draw where the
        // personal layer resolves. Never exchange a decorated baseline.
        if slot.personal.is_some() {
            return Err(CaptureError::Unsupported);
        }
        if slot.action_revision(&self.owner) != self.revision
            || live.capture_source.as_ref() != Some(&self.source)
            || slot.lists != self.lists
            || !same_data(
                live,
                &self.module.state().map_err(|_| CaptureError::Unsupported)?,
                &slot.props,
            )?
        {
            return Err(CaptureError::Stale);
        }
        let source = self
            .module
            .capture_source
            .clone()
            .ok_or(CaptureError::Unsupported)?;
        let slot = ws.slot_mut(&self.owner).ok_or(CaptureError::Missing)?;
        let module = slot.module.as_mut().ok_or(CaptureError::Missing)?;
        let view = slot.view.as_mut().ok_or(CaptureError::Missing)?;

        // Everything fallible precedes the swap. The read stamp, rules and
        // mounted children stay valid. Keep row closures with their own view.
        mem::swap(module, &mut self.module);
        mem::swap(view, &mut self.view);
        let notes = mem::take(&mut slot.notes);
        slot.apply_problems(mem::replace(&mut self.problems, notes));
        slot.stop_desktop_preview();
        slot.loads = slot.loads.wrapping_add(1);
        slot.desktop_preview.load = slot.loads;
        self.loads = slot.loads;
        slot.draws = slot.draws.wrapping_add(1);
        slot.cause = Some(ViewCause::Load);
        self.revision = slot.action_revision(&self.owner);
        self.source = source;
        ws.invalidate_entry_snapshot(&self.owner);
        Ok(())
    }
}

impl EditPreview {
    /// The private candidate tree until installation. Like the source
    /// capture, this can contain paths, messages and other personal data.
    pub fn view(&self) -> Option<&Node> {
        self.exchange.as_ref().map(|pending| &pending.view)
    }

    /// Number of built text nodes whose string changed.
    pub fn changed_texts(&self) -> usize {
        self.changes.texts
    }

    /// Number of built rows and columns whose gap changed.
    pub fn changed_layout(&self) -> usize {
        self.changes.layout
    }

    /// Number of built text nodes whose tone, weight or both changed.
    pub fn changed_styles(&self) -> usize {
        self.changes.styles
    }

    /// Install once, provided the authorized draw is still current.
    pub fn apply(
        &mut self,
        ws: &mut Workspace,
        grant: CaptureGrant<'_>,
    ) -> Result<EditUndo, CaptureError> {
        let exchange = self.exchange.as_mut().ok_or(CaptureError::Stale)?;
        exchange.swap(ws, grant)?;
        Ok(EditUndo {
            revision: exchange.revision.clone(),
            exchange: self.exchange.take(),
        })
    }
}

impl EditUndo {
    /// Revision installed by apply.
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// Restore once and return the new revision. Never rewind a later draw.
    pub fn undo(
        &mut self,
        ws: &mut Workspace,
        grant: CaptureGrant<'_>,
    ) -> Result<String, CaptureError> {
        let exchange = self.exchange.as_mut().ok_or(CaptureError::Stale)?;
        exchange.swap(ws, grant)?;
        let revision = exchange.revision.clone();
        self.exchange = None;
        Ok(revision)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
