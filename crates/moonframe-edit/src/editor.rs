//! A document with its undo and redo: what an app, a provider or an MCP
//! server keeps for each open edit.

use crate::{
    model::Document,
    ops::{Op, apply_all},
};

/// One change that can be undone: what it was called, and the edit on the
/// other side of it (before it, on the undo list; after it, on the redo
/// list). One copy a step: the other side is the edit as it stands when
/// the step is taken back or done again.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub label: String,
    /// Who made it: "you", an agent's name.
    pub by: String,
    other: Op,
    /// What `other` weighs, to keep undo within its budget.
    bytes: usize,
}

/// What `op` weighs written as JSON.
fn weight(op: &Op) -> usize {
    serde_json::to_vec(op).map_or(0, |bytes| bytes.len())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Editor {
    pub document: Document,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Bumped by every change, undo and redo: a version to compare.
    pub revision: u64,
    /// A smaller undo budget than [`BUDGET`], for tests.
    budget: Option<usize>,
}

/// How many steps of undo are kept.
const DEPTH: usize = 200;
/// The most undo keeps, all its copies together: past it the oldest steps
/// go, however few there are.
const BUDGET: usize = 256 << 20;

impl Editor {
    pub fn new(document: Document) -> Self {
        Self {
            document,
            ..Self::default()
        }
    }

    /// Applies `ops` as one step, all or none. `label` names it in the
    /// undo list; without one, the first operation's summary does.
    pub fn apply(&mut self, ops: &[Op], label: Option<&str>, by: &str) -> Result<(), String> {
        if ops.is_empty() {
            return Ok(());
        }
        let back = apply_all(&mut self.document, ops)?;
        let label = match label {
            Some(label) => label.to_owned(),
            None if ops.len() == 1 => ops[0].summary(),
            None => format!("{} and {} more", ops[0].summary(), ops.len() - 1),
        };
        self.undo.push(Step {
            label,
            by: by.to_owned(),
            bytes: weight(&back),
            other: back,
        });
        self.redo.clear();
        self.trim();
        self.revision += 1;
        Ok(())
    }

    /// Puts the document back as it was before the last step. False when
    /// there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        self.cross(true)
    }

    pub fn redo(&mut self) -> bool {
        self.cross(false)
    }

    /// Takes the last step back (or does the last undone one again): the
    /// edit becomes the step's other side, and the step moves to the other
    /// list holding the edit as it was.
    fn cross(&mut self, back: bool) -> bool {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(mut step) = from.pop() else {
            return false;
        };
        let now = Op::Restore {
            tracks: self.document.tracks.clone(),
            markers: self.document.markers.clone(),
            media: self.document.media.clone(),
        };
        let bytes = weight(&now);
        // The edit's own earlier (or later) state, taken whole: it is no
        // request to check, so no limit on a step's growth applies to it.
        let Op::Restore {
            tracks,
            markers,
            media,
        } = std::mem::replace(&mut step.other, now)
        else {
            from.push(step);
            return false;
        };
        self.document.tracks = tracks;
        self.document.markers = markers;
        self.document.media = media;
        step.bytes = bytes;
        to.push(step);
        self.trim();
        self.revision += 1;
        true
    }

    /// Drops the oldest steps past [`DEPTH`] of them or past [`BUDGET`]
    /// bytes, undo's first, then redo's.
    fn trim(&mut self) {
        let budget = self.budget.unwrap_or(BUDGET);
        let total = |e: &Self| e.undo.iter().chain(&e.redo).map(|s| s.bytes).sum::<usize>();
        while self.undo.len() > DEPTH || (total(self) > budget && !self.undo.is_empty()) {
            self.undo.remove(0);
        }
        while total(self) > budget && !self.redo.is_empty() {
            self.redo.remove(0);
        }
    }

    #[cfg(test)]
    pub(crate) fn with_budget(mut self, bytes: usize) -> Self {
        self.budget = Some(bytes);
        self
    }

    /// Replaces the document (a file opened, the user's own JSON), clearing
    /// undo.
    pub fn replace(&mut self, document: Document) {
        self.document = document;
        self.undo.clear();
        self.redo.clear();
        self.revision += 1;
    }

    /// The steps that can be undone, oldest first.
    pub fn history(&self) -> &[Step] {
        &self.undo
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// What Undo would undo.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }
}
