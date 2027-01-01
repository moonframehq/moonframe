//! What a frame painted. The list can change before the next paint, so the
//! ticks stay with the entries they index.

use {
    super::geometry::{self, Tick},
    moonframe_core::{Revision, RevisionTimeline},
    std::rc::Rc,
};

/// The dock's lens: the entry it is centered on, and how far it has opened.
#[derive(Clone, Copy)]
pub(super) struct Lens {
    pub focus: f32,
    pub strength: f32,
}

/// One tick laid out for a frame, with its day-boundary flag and unclipped
/// width. Its `tick.index` is guaranteed valid in [`Painted::model`].
#[derive(Clone, Copy, Debug)]
pub(super) struct PaintedTick {
    pub tick: Tick,
    pub major: bool,
    pub width: f32,
}

/// The ticks of one frame and the model they were laid out from. Only
/// [`Painted::new`] makes ticks, so each one's index is in that model.
pub(super) struct Painted {
    model: Rc<RevisionTimeline>,
    selected: Option<usize>,
    ticks: Vec<Tick>,
    max_tick_width: f32,
}

impl Painted {
    pub(super) fn new(
        model: Rc<RevisionTimeline>,
        selected: Option<usize>,
        start: usize,
        height: f32,
        lens: Lens,
    ) -> Self {
        let selected = selected.filter(|&index| index < model.entries.len());
        let ticks = geometry::ticks(
            model.entries.len(),
            start,
            height,
            lens.focus,
            lens.strength,
            &model.metrics,
        );
        let max_tick_width = ticks
            .iter()
            .map(|&tick| tick_width(&model, tick, selected, major(&model, tick.index)))
            .fold(0.0, f32::max);
        Self {
            model,
            selected,
            ticks,
            max_tick_width,
        }
    }

    pub(super) fn model(&self) -> &RevisionTimeline {
        &self.model
    }

    pub(super) fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub(super) fn is_empty(&self) -> bool {
        self.ticks.is_empty()
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = (PaintedTick, &Revision)> {
        self.ticks.iter().map(|&tick| {
            let is_major = major(&self.model, tick.index);
            let width = tick_width(&self.model, tick, self.selected, is_major);
            (
                PaintedTick {
                    tick,
                    major: is_major,
                    width,
                },
                &self.model.entries[tick.index],
            )
        })
    }

    pub(super) fn tick_y(&self, index: usize) -> Option<f32> {
        self.ticks
            .iter()
            .find(|tick| tick.index == index)
            .map(|tick| tick.y)
    }

    pub(super) fn nearby_max_width(&self, y: f32, radius: f32, floor: f32) -> f32 {
        self.ticks
            .iter()
            .filter(|near| (near.y - y).abs() < radius)
            .map(|&near| {
                tick_width(
                    &self.model,
                    near,
                    self.selected,
                    major(&self.model, near.index),
                )
            })
            .fold(floor, f32::max)
    }

    pub(super) fn nearest(&self, y: f32) -> Option<usize> {
        geometry::nearest(&self.ticks, y)
    }

    /// Returns the nearest painted entry's index in `current`, matching by stable
    /// id when `current` replaced the model these ticks were painted from.
    pub(super) fn nearest_in(&self, current: &Rc<RevisionTimeline>, y: f32) -> Option<usize> {
        let index = self.nearest(y)?;
        if Rc::ptr_eq(&self.model, current) {
            return Some(index);
        }
        let id = &self.model.entries[index].id;
        current.entries.iter().position(|entry| &entry.id == id)
    }

    pub(super) fn position(&self, y: f32) -> Option<f32> {
        geometry::position(&self.ticks, y)
    }

    /// The longest painted tick: shared by preview placement and rail hit testing.
    pub(super) fn rail_width(&self, available: f32) -> f32 {
        self.max_tick_width.min((available - 16.0).max(0.0))
    }
}

fn major(model: &RevisionTimeline, index: usize) -> bool {
    model.dates
        && model.entries[index].day.is_some()
        && (index == 0 || model.entries[index - 1].day != model.entries[index].day)
}

fn tick_width(model: &RevisionTimeline, tick: Tick, selected: Option<usize>, major: bool) -> f32 {
    let scale = if selected == Some(tick.index) {
        8.0 / 3.0
    } else if major {
        2.0
    } else {
        1.0
    };
    model.metrics.tick_width * (scale + (model.metrics.magnification - 1.0) * tick.influence)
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
    fn out_of_range_selected_is_discarded() {
        let current = model(6);
        let painted = Painted::new(current.clone(), Some(99), 0, 180.0, REST);
        assert_eq!(painted.selected(), None);
        let valid = Painted::new(current, Some(0), 0, 180.0, REST);
        assert_eq!(valid.selected(), Some(0));
        assert!(valid.rail_width(160.0) > painted.rail_width(160.0));
    }

    #[test]
    fn nearest_in_resolves_by_stable_id_across_models() {
        let original = model(6);
        let painted = Painted::new(original.clone(), None, 0, 180.0, REST);
        assert_eq!(painted.nearest_in(&original, 180.0), Some(5));

        let mut reordered = (*original).clone();
        reordered.entries = vec![original.entries[5].clone(), original.entries[0].clone()];
        let reordered = Rc::new(reordered);
        assert_eq!(painted.nearest_in(&reordered, 180.0), Some(0));
        assert_eq!(painted.nearest_in(&reordered, 0.0), Some(1));

        let shrunk = model(2);
        assert_eq!(painted.nearest_in(&shrunk, 180.0), None);
    }

    #[test]
    fn rail_width_clamps_to_available_space() {
        let painted = Painted::new(model(6), Some(0), 0, 180.0, REST);
        assert!(painted.rail_width(160.0) > 20.0);
        assert_eq!(painted.rail_width(24.0), 8.0);
        assert_eq!(painted.rail_width(10.0), 0.0);
    }
}
