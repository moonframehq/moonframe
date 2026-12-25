//! Agents at work in a window, in a build that runs none: nobody is there.

use {
    crate::{app::MoonframeApp, render::spots::Wanted},
    gpui_kit::*,
    moonframe_core::Workspace,
};

#[derive(Clone, Default)]
pub(crate) struct Presence {}

impl Presence {
    pub(crate) fn wanted(&self, _: &Workspace) -> Wanted {
        Wanted::new()
    }

    pub(crate) fn pressed(&self, _: Point<Pixels>) -> bool {
        false
    }

    pub(crate) fn is_empty(&self) -> bool {
        true
    }
}

impl MoonframeApp {
    pub(crate) fn presence_layer(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<AnyElement> {
        None
    }

    pub(crate) fn agents_yield(&mut self, _: &Window, _: &mut Context<Self>) {}

    pub(crate) fn user_took_over(&mut self, _: &mut Context<Self>) {}
}
