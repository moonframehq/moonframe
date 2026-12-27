//! `ui.cells`, as one Rune shape.

use {
    super::{Painter, Place},
    crate::style::looked,
    moonframe_core::{Cell, Cells, Part, States},
    rune::{Color, El, LineCap, Shape, canvas},
};

/// Adds a square in as few pieces as it takes: a wide line for a sharp one,
/// a dot for a round one, and for any other a round-capped line along its top
/// and bottom with a sharp one between. Its outline as a polygon would be ten
/// triangles.
fn square(shape: Shape, cell: &Cell, color: Color) -> Shape {
    let (left, right) = (cell.x, cell.x + cell.side);
    let middle = cell.y + cell.side / 2.;
    let radius = cell.radius.min(cell.side / 2.);
    let sharp = |shape: Shape, height: f32| {
        shape.line(
            [left, middle],
            [right, middle],
            height,
            LineCap::Butt,
            color,
        )
    };
    if radius <= 0. {
        return sharp(shape, cell.side);
    }
    // The pieces overlap, which a translucent color would show.
    if color.a < 1. {
        return shape.fill(outline(cell, radius), color);
    }
    let round = |shape: Shape, y: f32| {
        shape.line(
            [left + radius, y],
            [right - radius, y],
            radius * 2.,
            LineCap::Round,
            color,
        )
    };
    let between = cell.side - radius * 2.;
    if between <= 0. {
        return round(shape, middle);
    }
    let shape = round(shape, cell.y + radius);
    let shape = round(shape, cell.y + cell.side - radius);
    sharp(shape, between)
}

/// A square's outline, its corners cut in two: at a few pixels wide that is
/// as round as they look.
fn outline(cell: &Cell, radius: f32) -> Vec<[f32; 2]> {
    let (left, top) = (cell.x, cell.y);
    let (right, bottom) = (left + cell.side, top + cell.side);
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
            shape = square(shape, &cell, colors[cell.look]);
        }
        let element = canvas(shape)
            .key(place.path.clone())
            .w(cells.width())
            .h(cells.height());
        looked(element, &look, None, self.palette)
    }
}
