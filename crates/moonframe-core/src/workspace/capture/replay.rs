//! One owner, drawn from the captured inputs in a fresh Luau state.

mod sequence;

pub use sequence::{InteractionPreview, InteractionReplay};

use {
    crate::{
        Data, Error, ListWindow, Node, Stylesheet,
        component::Library,
        module::{AppData, Module, Program, Reads},
        workspace::capture::{CaptureError, ComponentCapture, ReplayResult},
    },
    std::{collections::BTreeMap, rc::Rc},
};

impl ComponentCapture {
    /// Rebuild the checked tree, including the captured list windows. A match
    /// requires both the full node and the observed app reads to agree.
    /// Neither the live owner nor its providers participate.
    pub fn replay(&self) -> Result<ReplayResult, CaptureError> {
        self.render(self)
    }

    /// Run another trusted capture's code on this owner's frozen inputs.
    /// Only the host can supply a candidate. Never accept untrusted code
    /// for a capture containing private data. A match means the candidate
    /// reproduces its expected draw on the live inputs, before installation.
    pub fn matches_candidate(&self, candidate: &Self) -> Result<bool, CaptureError> {
        if self.owner != candidate.owner || self.component != candidate.component {
            return Err(CaptureError::Denied);
        }
        if self.reads != candidate.reads || self.strict != candidate.strict {
            return Err(CaptureError::Unsupported);
        }
        Ok(self.render(candidate)?.matches)
    }

    fn render(&self, code: &Self) -> Result<ReplayResult, CaptureError> {
        let program = match (code.source.as_deref(), code.component.as_deref()) {
            (Some(source), None) => Program::Mod(source),
            (None, Some(name)) => Program::Component(name),
            _ => return Err(CaptureError::Replay),
        };
        let (view, reads) = Inputs {
            owner: &self.owner,
            state: &self.state,
            props: &self.props,
            app: &self.app,
            lists: &self.lists,
            strict: self.strict,
        }
        .render(program, &code.library, &code.sheet)?;
        Ok(ReplayResult {
            matches: reads == self.reads && view == *code.expected,
            view,
        })
    }
}

pub(super) struct Inputs<'a> {
    pub(super) owner: &'a str,
    pub(super) state: &'a Data,
    pub(super) props: &'a Data,
    pub(super) app: &'a Rc<AppData>,
    pub(super) lists: &'a BTreeMap<String, ListWindow>,
    pub(super) strict: bool,
}

impl Inputs<'_> {
    pub(super) fn render(
        self,
        program: Program<'_>,
        library: &Library,
        sheet: &Stylesheet,
    ) -> Result<(Node, Reads), CaptureError> {
        let mut module = self.open(program, library, sheet)?;
        self.draw(&mut module, sheet)
    }

    fn open(
        &self,
        program: Program<'_>,
        library: &Library,
        sheet: &Stylesheet,
    ) -> Result<Module, CaptureError> {
        let module = Module::replay(self.owner, program, self.state, self.props, library)
            .map_err(|_| CaptureError::Replay)?;
        module.rules(sheet).map_err(|_| CaptureError::Replay)?;
        Ok(module)
    }

    fn draw(&self, module: &mut Module, sheet: &Stylesheet) -> Result<(Node, Reads), CaptureError> {
        let (view, problems, reads) = module
            .render_view(self.app, sheet, self.lists, self.strict, None)
            .map_err(|_| CaptureError::Replay)?;
        if problems.iter().any(Error::is_broken) {
            return Err(CaptureError::Replay);
        }
        Ok((view, reads))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
