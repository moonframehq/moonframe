use crate::{Color, Look};

/// Many small squares in rows, each in the look its letter names: machines,
/// jobs or sandboxes at a glance. One element however many there are, so a
/// view that changes several times a second builds a string, not a box each.
#[derive(Clone, Debug, PartialEq)]
pub struct Cells {
    pub look: Look,
    /// A letter per square, row by row; one with no look leaves its place
    /// empty. ASCII.
    pub cells: String,
    /// Squares in a row.
    pub columns: usize,
    /// A square's side and the room between two, in pixels.
    pub size: f32,
    pub gap: f32,
    /// How round the corners of a whole square are; a smaller one's follow.
    pub radius: f32,
    pub looks: Vec<CellLook>,
}

/// How the squares of one letter look.
#[derive(Clone, Debug, PartialEq)]
pub struct CellLook {
    pub letter: u8,
    pub color: Color,
    /// Its side as a share of `size`, in the middle of its place.
    pub scale: f32,
}

/// One square to paint, in pixels from the element's corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    /// Its place in [`Cells::looks`].
    pub look: usize,
    pub x: f32,
    pub y: f32,
    pub side: f32,
    pub radius: f32,
}

impl Cells {
    /// Pixels from one square to the next.
    fn pitch(&self) -> f32 {
        self.size + self.gap
    }

    pub fn width(&self) -> f32 {
        self.columns as f32 * self.pitch() - self.gap
    }

    pub fn height(&self) -> f32 {
        let rows = self.cells.len().div_ceil(self.columns);
        (rows as f32 * self.pitch() - self.gap).max(0.0)
    }

    /// The squares to paint, in order.
    pub fn squares(&self) -> impl Iterator<Item = Cell> + '_ {
        let mut by_letter = [None; 256];
        for (index, look) in self.looks.iter().enumerate() {
            by_letter[usize::from(look.letter)] = Some((index, look.scale));
        }
        let pitch = self.pitch();
        self.cells
            .bytes()
            .enumerate()
            .filter_map(move |(place, letter)| {
                let (look, scale) = by_letter[usize::from(letter)]?;
                let side = self.size * scale;
                let inset = (self.size - side) / 2.0;
                Some(Cell {
                    look,
                    x: (place % self.columns) as f32 * pitch + inset,
                    y: (place / self.columns) as f32 * pitch + inset,
                    side,
                    radius: self.radius * scale,
                })
            })
    }
}
