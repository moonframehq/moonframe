//! Capture one cached draw without running a view, opening a file or
//! following a mount into another owner's VM.

use {
    crate::{
        Data, InstanceOf, Node, Slot, Workspace,
        module::{AppData, Reads},
        workspace::{
            DEMO,
            capture::{CaptureError, CaptureGrant, ComponentCapture},
            render::BUILT,
        },
    },
    std::{collections::BTreeSet, fmt, rc::Rc, sync::Arc},
};

mod budget;

const MAX_KEYS: usize = 64;
const MAX_KEY_BYTES: usize = 256;
const MAX_OWNER_BYTES: usize = 1024;
const MAX_WINDOWS: usize = 256;
pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 16;

// Only built-ins with a closed schema. Other built-ins can include host
// fields or another module's declarations (e.g. app.kinds has tab props).
const IMPLICIT: &[&str] = &["dark", "modifiers", "window", "zoom"];

impl Workspace {
    /// The same revision as [`Workspace::view_actions`], without building an
    /// action catalog or copying any private values. A valid revision does
    /// not guarantee that the inputs will fit or that the VM can be copied.
    pub fn component_revision(
        &self,
        owner: &str,
        grant: CaptureGrant<'_>,
    ) -> Result<String, CaptureError> {
        let (slot, _) = self.capture_slot(owner, grant, None)?;
        Ok(slot.action_revision(owner))
    }

    pub(super) fn capture_slot(
        &self,
        owner: &str,
        grant: CaptureGrant<'_>,
        lifetime: Option<u64>,
    ) -> Result<(&Slot, &BTreeSet<String>), CaptureError> {
        if grant.owner != owner {
            return Err(CaptureError::Denied);
        }
        if owner.len() > MAX_OWNER_BYTES
            || grant.inputs.len() > MAX_KEYS
            || grant.inputs.iter().any(|key| key.len() > MAX_KEY_BYTES)
        {
            return Err(CaptureError::Limit);
        }
        let slot = self.slot(owner).ok_or(CaptureError::Missing)?;
        // A replacement with the same name cannot be inspected with the
        // original ticket, even to diagnose its errors or new input reads.
        if lifetime.is_some_and(|saved| saved != slot.action_lifetime(owner)) {
            return Err(CaptureError::Stale);
        }
        if owner.starts_with(DEMO) {
            return Err(CaptureError::Unsupported);
        }
        if slot.error().is_some()
            || !slot.broken().is_empty()
            || self.style_error.is_some()
            || !self
                .view_problems(&BTreeSet::from([owner.to_owned()]))
                .is_empty()
        {
            return Err(CaptureError::Broken);
        }
        if slot.view().is_none() || slot.module.is_none() {
            return Err(CaptureError::Missing);
        }
        let Reads::Keys(keys) = &slot.reads else {
            return Err(CaptureError::Unsupported);
        };
        if keys.len() > MAX_KEYS
            || keys.iter().any(|key| key.len() > MAX_KEY_BYTES)
            || slot.lists.len() > MAX_WINDOWS
            || slot.lists.keys().any(|key| key.len() > MAX_KEY_BYTES)
        {
            return Err(CaptureError::Limit);
        }
        if keys
            .iter()
            .any(|key| !IMPLICIT.contains(&key.as_str()) && !grant.inputs.contains(&key.as_str()))
        {
            return Err(CaptureError::Denied);
        }

        // A sleeping pane can keep its revision even after an update, a
        // window change or a new provider publication. Use the draw cache's
        // whole-key check: an edit may start using a skipped sibling.
        let window = self
            .window_owner(owner)
            .and_then(|home| self.mod_windows.get(home))
            .copied();
        if slot
            .check_inputs(self.style_generation, self.seen_by(owner).1, window, false)
            .is_some()
        {
            return Err(CaptureError::Stale);
        }

        if keys
            .iter()
            .any(|key| !BUILT.contains(&key.as_str()) && self.host_problems.contains_key(key))
        {
            return Err(CaptureError::Broken);
        }
        Ok((slot, keys))
    }

    /// Freeze the owner identified by a current [`Workspace::view_actions`]
    /// revision. The host must authorize this owner independently of action
    /// access. Every external read, even of an absent key, needs a grant.
    pub fn capture_component(
        &self,
        owner: &str,
        revision: &str,
        grant: CaptureGrant<'_>,
    ) -> Result<ComponentCapture, CaptureError> {
        let (slot, keys) = self.capture_slot(owner, grant, None)?;
        if slot.action_revision(owner) != revision {
            return Err(CaptureError::Stale);
        }

        let expected = slot.view().ok_or(CaptureError::Missing)?;
        let module = slot.module.as_ref().ok_or(CaptureError::Missing)?;
        let mut budget = Budget(MAX_BYTES);
        let mut app = AppData::new();
        // The lens includes the actual window override and any scoped row
        // refresh. Keep neither the lens nor its unrelated provider handles.
        let drawn = module.capture_app();
        for key in keys {
            if let Some(value) = drawn.get(key) {
                budget.data(value, 0)?;
                app.insert(key.clone(), value.clone());
            }
        }
        let props = module.props().map_err(|_| CaptureError::Unsupported)?;
        if props != slot.props {
            return Err(CaptureError::Stale);
        }
        let state = module.state().map_err(|_| CaptureError::Unsupported)?;
        budget.data(&props, 0)?;
        budget.data(&state, 0)?;

        let component = match self.instances.get(owner).map(|mounted| &mounted.of) {
            Some(InstanceOf::Component(name)) => Some(name.clone()),
            _ => None,
        };
        let source = module.capture_source.clone();
        if source.is_some() == component.is_some() {
            return Err(CaptureError::Unsupported);
        }
        if source.as_ref().is_some_and(|text| text.len() > MAX_BYTES) {
            return Err(CaptureError::Limit);
        }
        // The live reader limits nodes, but many nodes can repeat the
        // same large string or message. Preflight before deep cloning.
        check_view_budget(expected)?;
        Ok(ComponentCapture {
            owner: owner.to_owned(),
            revision: revision.to_owned(),
            picked_action: None,
            lifetime: slot.action_lifetime(owner),
            source,
            component,
            library: self.library_for(owner).clone(),
            sheet: self.stylesheet.clone(),
            state,
            props,
            app: Rc::new(app),
            reads: slot.reads.clone(),
            lists: slot.lists.clone(),
            strict: slot.strict,
            expected: Arc::new(expected.clone()),
        })
    }
}

impl ComponentCapture {
    /// Recheck the grant and mount lifetime against the latest valid draw.
    /// A later draw may pass. Callers must still check action permissions
    /// and the current action revision before dispatching a command.
    pub fn check_owner(&self, ws: &Workspace, grant: CaptureGrant<'_>) -> Result<(), CaptureError> {
        ws.capture_slot(&self.owner, grant, Some(self.lifetime))
            .map(|_| ())
    }

    /// Compare the live checked tree and read set with the original draw.
    /// Never executes code, clones a tree, or follows a fresh mount with
    /// the same key. A successful undo can match on a newer revision.
    pub fn matches_live(
        &self,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
    ) -> Result<bool, CaptureError> {
        let (slot, _) = ws.capture_slot(&self.owner, grant, Some(self.lifetime))?;
        Ok(slot.reads == self.reads && slot.view() == Some(&self.expected))
    }
}

pub(super) fn check_view_budget(view: &Node) -> Result<(), CaptureError> {
    Budget(MAX_BYTES).node(view)
}

pub(super) struct Budget(pub(super) usize);

impl Budget {
    pub(super) fn spend(&mut self, bytes: usize) -> Result<(), CaptureError> {
        self.0 = self.0.checked_sub(bytes).ok_or(CaptureError::Limit)?;
        Ok(())
    }

    pub(super) fn data(&mut self, data: &Data, depth: usize) -> Result<(), CaptureError> {
        if depth > MAX_DEPTH {
            return Err(CaptureError::Limit);
        }
        self.spend(size_of::<Data>())?;
        match data {
            Data::VirtualList(_) => return Err(CaptureError::Unsupported),
            Data::String(text) => self.spend(text.len())?,
            Data::List(values) => {
                for value in values {
                    self.data(value, depth + 1)?;
                }
            },
            Data::Map(fields) => {
                for (key, value) in fields {
                    self.spend(size_of::<String>())?;
                    self.spend(key.len())?;
                    self.data(value, depth + 1)?;
                }
            },
            Data::Nil | Data::Bool(_) | Data::Integer(_) | Data::Number(_) => {},
        }
        Ok(())
    }
}

// The guard counts compact Debug bytes, not serialized data or heap
// capacity. No text is retained or logged.
impl fmt::Write for Budget {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.spend(text.len()).map_err(|_| fmt::Error)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
