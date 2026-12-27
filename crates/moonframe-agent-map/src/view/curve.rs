//! A line between two sessions, bent so that those that cross can be told
//! apart.

/// How far a line swings out, as a part of its length.
const BEND: f32 = 0.16;
/// One shorter than this looks the same straight, and costs less.
const SHORT: f32 = 12.0;

#[derive(Clone, Copy)]
pub(super) struct Curve {
    pub(super) from: [f32; 2],
    pub(super) to: [f32; 2],
    pub(super) bend: Option<[f32; 2]>,
}

impl Curve {
    /// From one to the other, swinging out to the same side of the way there.
    pub(super) fn new(from: [f32; 2], to: [f32; 2]) -> Self {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let bend = (dx.hypot(dy) >= SHORT).then(|| {
            [
                (from[0] + to[0]) / 2.0 - dy * BEND,
                (from[1] + to[1]) / 2.0 + dx * BEND,
            ]
        });
        Self { from, to, bend }
    }

    /// The first `part` of it, 0 to 1, along the same curve.
    pub(super) fn until(self, part: f32) -> Self {
        if part >= 1.0 {
            return self;
        }
        let on =
            |a: [f32; 2], b: [f32; 2]| [a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part];
        let Some(bend) = self.bend else {
            return Self {
                to: on(self.from, self.to),
                ..self
            };
        };
        let near = on(self.from, bend);
        Self {
            from: self.from,
            to: on(near, on(bend, self.to)),
            bend: Some(near),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_grows_along_its_own_curve() {
        let whole = Curve::new([0.0, 0.0], [100.0, 0.0]);
        assert_eq!(whole.bend, Some([50.0, 16.0]));
        assert_eq!(whole.until(0.0).to, [0.0, 0.0]);
        assert_eq!(whole.until(0.5).to, [50.0, 8.0]);
        assert_eq!(whole.until(1.0).to, [100.0, 0.0]);
        let short = Curve::new([0.0, 0.0], [10.0, 0.0]);
        assert_eq!((short.bend, short.until(0.5).to), (None, [5.0, 0.0]));
    }
}
