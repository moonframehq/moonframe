/// Logical pixels in the coordinate system of the containing object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub(super) fn relative_to(self, rect: Rect) -> Self {
        // Only called on contained points, so both differences fit.
        Self::new(self.x - rect.x, self.y - rect.y)
    }
}

/// Half-open logical rectangle. Nonpositive extents denote empty rectangles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub fn contains(self, point: Point) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x.saturating_sub(self.x) < self.width
            && point.y.saturating_sub(self.y) < self.height
    }

    pub fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        // Measure remaining extents instead of adding a possibly overflowing far edge.
        let width = self
            .width
            .saturating_sub(x.saturating_sub(self.x))
            .min(other.width.saturating_sub(x.saturating_sub(other.x)));
        let height = self
            .height
            .saturating_sub(y.saturating_sub(self.y))
            .min(other.height.saturating_sub(y.saturating_sub(other.y)));
        let rect = Self::new(x, y, width, height);
        (!rect.is_empty()).then_some(rect)
    }

    pub(super) fn translated(self, origin: Self) -> Self {
        Self {
            x: self.x.saturating_add(origin.x),
            y: self.y.saturating_add(origin.y),
            ..self
        }
    }
}
