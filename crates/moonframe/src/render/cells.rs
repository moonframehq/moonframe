//! `ui.cells`: every square painted as a quad of one element.

use {
    super::{
        Cx, Draw, Painter, Place,
        styling::{LookExt as _, StyleExt as _},
    },
    crate::color::ThemeColor,
    gpui_kit::{component::ActiveTheme, *},
    moonframe_core::{Cells, Part},
};

impl<'w> Draw<'w> for Cells {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::Cells, &self.look, false, place);
        let theme = cx.theme();
        let colors: Vec<Hsla> = self
            .looks
            .iter()
            .map(|look| look.color.hsla(theme))
            .collect();
        let length = crate::zoom::px;
        let quads: Vec<PaintQuad> = self
            .squares()
            .map(|cell| {
                let bounds = Bounds::new(
                    point(length(cell.x), length(cell.y)),
                    size(length(cell.side), length(cell.side)),
                );
                fill(bounds, colors[cell.look]).corner_radii(length(cell.radius))
            })
            .collect();
        let plot = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for mut quad in quads {
                    quad.bounds.origin += bounds.origin;
                    window.paint_quad(quad);
                }
            },
        )
        .size_full();
        div()
            .id(place.id())
            .relative()
            .flex_shrink_0()
            .look(&look, theme)
            .edges(look.base.border, &look.base, theme)
            .w(length(self.width()))
            .h(length(self.height()))
            .child(plot)
            .into_any_element()
    }
}
