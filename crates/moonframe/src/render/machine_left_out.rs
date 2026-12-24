//! Diagnostic for a virtual machine requested in a build without it.

use {
    super::{Cx, Draw, Painter, Place, problem},
    gpui_kit::AnyElement,
    moonframe_core::Machine,
};

impl<'w> Draw<'w> for Machine {
    fn draw(&'w self, _: &mut Painter<'w, '_>, _: &Place<'w>, cx: Cx) -> AnyElement {
        problem(
            "virtual machine support was left out of this build; enable `machine`".into(),
            cx,
        )
    }
}
