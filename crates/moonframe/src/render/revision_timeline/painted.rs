//! What a frame painted. The list can change before the next paint, so the
//! ticks stay with the entries they index.

use {
    super::{
        geometry::{self, Tick},
        paint,
    },
    moonframe_core::RevisionTimeline,
    std::rc::Rc,
};

/// The dock's lens: the entry it is centered on, and how far it has opened.
#[derive(Clone, Copy)]
pub(super) struct Lens {
    pub focus: f32,
    pub strength: f32,
}

/// The ticks of one frame and the model they were laid out from. Only
/// [`Painted::new`] makes ticks, so each one's index is in that model.
pub(super) struct Painted {
    model: Rc<RevisionTimeline>,
    selected: Option<usize>,
    ticks: Vec<Tick>,
}

impl Painted {
    /// Before the first paint.
    pub(super) fn nothing(model: Rc<RevisionTimeline>) -> Self {
        Self {
            model,
            selected: None,
            ticks: Vec::new(),
        }
    }

    pub(super) fn new(
        model: Rc<RevisionTimeline>,
        selected: Option<usize>,
        start: usize,
        height: f32,
        lens: Lens,
    ) -> Self {
        let ticks = geometry::ticks(
            model.entries.len(),
            start,
            height,
            lens.focus,
            lens.strength,
            &model.metrics,
        );
        Self {
            model,
            selected,
            ticks,
        }
    }

    pub(super) fn model(&self) -> &RevisionTimeline {
        &self.model
    }

    pub(super) fn ticks(&self) -> &[Tick] {
        &self.ticks
    }

    pub(super) fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub(super) fn nearest(&self, y: f32) -> Option<usize> {
        geometry::nearest(&self.ticks, y)
    }

    pub(super) fn position(&self, y: f32) -> Option<f32> {
        geometry::position(&self.ticks, y)
    }

    /// The longest painted tick: shared by preview placement and rail hit testing.
    pub(super) fn rail_width(&self, available: f32) -> f32 {
        self.ticks
            .iter()
            .map(|tick| paint::tick_width(&self.model, tick, self.selected))
            .fold(0.0, f32::max)
            .min((available - 16.0).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        moonframe_core::{
            Look, Revision, TimelineEmphasis, TimelineLabels, TimelineMetrics, TimelineSide,
        },
    };

    /// Entries that each start a day, so every tick's width reads its entry.
    fn model(count: usize) -> Rc<RevisionTimeline> {
        Rc::new(RevisionTimeline {
            look: Look::default(),
            id: None,
            entries: (0..count)
                .map(|index| Revision {
                    id: index.to_string(),
                    day: Some(format!("Day {index}")),
                    label: String::new(),
                    summary: None,
                })
                .collect(),
            selected: None,
            select: None,
            to: None,
            width: None,
            height: None,
            grow: false,
            disabled: false,
            metrics: TimelineMetrics::default(),
            side: TimelineSide::Left,
            labels: TimelineLabels::Hover,
            dates: true,
            preview: true,
            card_width: None,
            summary_lines: 1,
            emphasis: TimelineEmphasis::Label,
        })
    }

    const REST: Lens = Lens {
        focus: 0.0,
        strength: 0.0,
    };

    #[test]
    fn ticks_outlive_the_list_they_were_painted_from() {
        let mut current = model(6);
        let painted = Painted::new(current.clone(), None, 0, 180.0, REST);
        let width = painted.rail_width(160.0);
        current = model(1);
        assert_eq!(painted.rail_width(160.0), width);
        assert_eq!(painted.nearest(180.0), Some(5));
        let painted = Painted::new(current, None, 0, 180.0, REST);
        assert_eq!(painted.nearest(180.0), Some(0));
    }

    #[test]
    fn a_frame_shares_its_model() {
        let model = model(6);
        let painted = Painted::new(model.clone(), None, 0, 180.0, REST);
        assert!(std::ptr::eq(painted.model(), model.as_ref()));
    }

    #[test]
    fn nothing_painted_has_no_rail_or_target() {
        let painted = Painted::nothing(model(6));
        assert_eq!(painted.rail_width(160.0), 0.0);
        assert_eq!(painted.nearest(10.0), None);
        assert_eq!(painted.position(10.0), None);
    }
}
