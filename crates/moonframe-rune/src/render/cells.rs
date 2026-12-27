//! `ui.cells`, as one Rune shape.

use {
    super::{Painter, Place},
    crate::style::looked,
    moonframe_core::{Cell, Cells, Part, States},
    rune::{Color, El, Shape, canvas},
};

/// A square's outline, its corners cut in two: at a few pixels wide that is
/// as round as they look.
fn square(cell: &Cell) -> Vec<[f32; 2]> {
    let (left, top) = (cell.x, cell.y);
    let (right, bottom) = (left + cell.side, top + cell.side);
    let radius = cell.radius.min(cell.side / 2.);
    if radius <= 0. {
        return vec![[left, top], [right, top], [right, bottom], [left, bottom]];
    }
    // Where the middle of a rounded corner is, from each edge.
    let near = radius * (1. - std::f32::consts::FRAC_1_SQRT_2);
    vec![
        [left + radius, top],
        [right - radius, top],
        [right - near, top + near],
        [right, top + radius],
        [right, bottom - radius],
        [right - near, bottom - near],
        [right - radius, bottom],
        [left + radius, bottom],
        [left + near, bottom - near],
        [left, bottom - radius],
        [left, top + radius],
        [left + near, top + near],
    ]
}

impl<'w> Painter<'w> {
    pub(super) fn cells(&self, cells: &'w Cells, place: &Place<'w>) -> El {
        let look = self.look(Part::Cells, &cells.look, States::default(), place);
        let colors: Vec<Color> = cells
            .looks
            .iter()
            .map(|look| self.palette.color(&look.color))
            .collect();
        let mut shape = Shape::new();
        for cell in cells.squares() {
            shape = shape.fill(square(&cell), colors[cell.look]);
        }
        let element = canvas(shape)
            .key(place.path.clone())
            .w(cells.width())
            .h(cells.height());
        looked(element, &look, None, self.palette)
    }
}
