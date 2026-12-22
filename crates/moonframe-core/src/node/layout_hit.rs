//! Host-only identity for a private control in one checked draw. Never put
//! this in the inspector report or a client message.
use crate::{CaptureError, CaptureGrant, Node, Workspace};

pub struct LayoutHit {
    owner: String,
    revision: String,
    address: usize,
}

impl std::fmt::Debug for LayoutHit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LayoutHit(..)")
    }
}

impl LayoutHit {
    /// Owner that drew this private control.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// Action revision of the checked draw this hit belongs to.
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// Record while drawing a row, before any later view can replace it.
    /// Only an inspector should pay for this. Hit testing and clipping stay
    /// with the renderer. Never derive identity from a label or click message.
    pub fn record(ws: &Workspace, owner: &str, node: &Node) -> Option<Self> {
        if !matches!(node, Node::Stack(_))
            || !node.has_public_layout()
            || node.semantic_action().is_some()
        {
            return None;
        }
        Some(Self {
            owner: owner.into(),
            revision: ws.slot(owner)?.action_revision(owner),
            address: std::ptr::from_ref(node).addr(),
        })
    }

    /// Only compare addresses within this revision. Never dereference a saved
    /// pointer. A copied tree, another workspace or a replaced slot cannot match.
    /// Like component layout review, support only stack ancestors.
    pub fn resolve<'w>(
        &'w self,
        ws: &'w Workspace,
        grant: CaptureGrant<'_>,
    ) -> Result<(&'w str, &'w Node), CaptureError> {
        let (revision, node, _) = self.resolve_with_ancestors(ws, grant)?;
        Ok((revision, node))
    }

    /// Same as [`Self::resolve`], also returning same-owner ancestor nodes
    /// (outermost first) for on-demand style inheritance provenance.
    pub fn resolve_with_ancestors<'w>(
        &'w self,
        ws: &'w Workspace,
        grant: CaptureGrant<'_>,
    ) -> Result<(&'w str, &'w Node, Vec<&'w Node>), CaptureError> {
        if ws.component_revision(&self.owner, grant)? != self.revision {
            return Err(CaptureError::Stale);
        }
        let root = ws
            .slot(&self.owner)
            .and_then(|slot| slot.view())
            .ok_or(CaptureError::Missing)?;
        let mut ancestors = Vec::new();
        let node = self
            .find(root, &mut ancestors)
            .ok_or(CaptureError::Missing)?;
        Ok((&self.revision, node, ancestors))
    }

    fn find<'w>(&self, node: &'w Node, ancestors: &mut Vec<&'w Node>) -> Option<&'w Node> {
        let Node::Stack(stack) = node else {
            return None;
        };
        if std::ptr::from_ref(node).addr() == self.address {
            return (node.has_public_layout() && node.semantic_action().is_none()).then_some(node);
        }
        ancestors.push(node);
        for child in &stack.children {
            if let Some(found) = self.find(child, ancestors) {
                return Some(found);
            }
        }
        ancestors.pop();
        None
    }
}
