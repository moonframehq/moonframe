//! `app:text`: the text a mod or a region draws, and the most recent text
//! the user selected in this app's windows, back to the mod that asked.
//! The selection is noted as the user lets go of the pointer, so it stays
//! known after a click into a field clears it on screen.

use {
    super::*,
    moonframe_core::{
        Error, SHELL, Selected, TextRequest, WindowRestoreRequest, WindowStateRequest,
    },
};

impl MoonframeApp {
    /// Notes that the user selected `text` in what `owner` draws.
    #[cfg_attr(not(feature = "markdown"), allow(dead_code))]
    pub(crate) fn remember_selection(&mut self, owner: &str, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            self.selected = Some(Selected {
                text: text.to_owned(),
                owner: owner.to_owned(),
            });
        }
    }

    /// Answers the mod `from`'s `app:text`.
    pub(super) fn text_request(
        &mut self,
        from: &str,
        request: TextRequest,
        cx: &mut Context<Self>,
    ) {
        let text = request
            .of
            .as_ref()
            .and_then(|of| self.workspace.drawn_text_for(from, of));
        let selected = (self.selected.clone())
            .filter(|selected| self.workspace.may_read_text(from, &selected.owner));
        let answer = request.answer(text, selected);
        self.deliver(from, answer, cx);
    }

    /// Answers the shell's `app:window-state`, or a component's it drew.
    pub(super) fn window_state(
        &mut self,
        from: &str,
        request: WindowStateRequest,
        cx: &mut Context<Self>,
    ) {
        if from.split('/').next() != Some(SHELL) {
            self.workspace.refuse(
                from,
                Error::new("`app:window-state`: only the shell may read what a mod keeps"),
            );
            return;
        }
        let state = self
            .workspace
            .window_state(&request.of, request.id.as_deref());
        let sketch = request
            .sketch
            .then(|| {
                self.workspace
                    .window_sketch(&request.of, request.id.as_deref())
            })
            .flatten();
        self.deliver(from, request.answer(state, sketch), cx);
    }

    /// Does the shell's `app:window-restore`, or a component's it drew.
    pub(super) fn window_restore(
        &mut self,
        from: &str,
        request: WindowRestoreRequest,
        cx: &mut Context<Self>,
    ) {
        if from.split('/').next() != Some(SHELL) {
            self.workspace.refuse(
                from,
                Error::new("`app:window-restore`: only the shell may change what a mod keeps"),
            );
            return;
        }
        self.workspace
            .restore_window(&request.of, &request.id, request.state);
        self.flush(from, cx);
    }
}
