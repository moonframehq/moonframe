//! `fit` on a row: what it draws follows the room it gets, in the same
//! layout, so nothing in it is squeezed over its neighbor.
//!
//! - `"one"` draws one of its children, versions of the same thing from the
//!   widest to the narrowest: the first that fits, else the last.
//! - `"all"` draws them side by side. Short of room, the last child gives way
//!   first, stepping through the narrower versions of the `fit` rows inside
//!   it, then the one before it; when all are at their narrowest, whole
//!   children leave, from the last. The first always stays.
//!
//! Each such row knows every width it can take ([`Sizes`]) before its parent
//! is laid out, and tells the `fit` row around it, which picks widths that
//! the ones inside then match by themselves. A row holds at most one `fit`
//! row for this to be exact; two inside one child share what it loses.

use {
    gpui_kit::*,
    moonframe_core::{Align, Justify, Node, RowFit, Space, Stack},
    std::cell::RefCell,
};

/// Layout rounds to whole device pixels: less than this over is not over.
const SLACK: f32 = 0.75;

thread_local! {
    /// For each `fit` row being measured, outermost first, the widths the
    /// ones inside its current child can take.
    static INSIDE: RefCell<Vec<Vec<Vec<f32>>>> = const { RefCell::new(Vec::new()) };
}

/// The widths of a row's children, each from its widest to its narrowest.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sizes {
    children: Vec<Vec<f32>>,
    gap: f32,
}

impl Sizes {
    /// How a row of all of them can be drawn, widest first: for each, the
    /// width of every child still there.
    fn stages(&self) -> Vec<Vec<f32>> {
        let mut widths: Vec<f32> = self
            .children
            .iter()
            .map(|steps| steps.first().copied().unwrap_or_default())
            .collect();
        let mut stages = vec![widths.clone()];
        for (index, steps) in self.children.iter().enumerate().rev() {
            for step in steps.iter().skip(1) {
                widths[index] = *step;
                stages.push(widths.clone());
            }
        }
        while widths.len() > 1 {
            widths.pop();
            stages.push(widths.clone());
        }
        stages
    }

    fn total(&self, widths: &[f32]) -> f32 {
        widths.iter().sum::<f32>() + self.gap * widths.len().saturating_sub(1) as f32
    }

    /// The widths this row can take, widest first.
    fn totals(&self, fit: RowFit) -> Vec<f32> {
        match fit {
            RowFit::One => self
                .children
                .iter()
                .filter_map(|steps| steps.first().copied())
                .collect(),
            RowFit::All => self
                .stages()
                .iter()
                .map(|widths| self.total(widths))
                .collect(),
        }
    }
}

/// The first of `totals` within `room`, else the last.
fn first_within(totals: &[f32], room: f32) -> usize {
    totals
        .iter()
        .position(|total| *total <= room + SLACK)
        .unwrap_or(totals.len().saturating_sub(1))
}

/// The widths a child of `natural` width can take, given those of the `fit`
/// rows inside it.
fn steps(natural: f32, inside: &[Vec<f32>]) -> Vec<f32> {
    let mut steps = vec![natural];
    let mut width = natural;
    for totals in inside.iter().rev() {
        let Some(widest) = totals.first() else {
            continue;
        };
        let start = width;
        for total in &totals[1..] {
            let next = start - (widest - total);
            // A version no narrower than the last is no step.
            if next < width {
                width = next.max(0.);
                steps.push(width);
            }
        }
    }
    steps
}

/// A `fit` row's children, as one element filling it.
struct FitRow {
    fit: RowFit,
    children: Vec<AnyElement>,
    /// Which children take the room left over; empty for none.
    grows: Vec<bool>,
    gap: Pixels,
    align: AlignItems,
    justify: Justify,
}

struct Measured {
    ids: Vec<LayoutId>,
    sizes: Sizes,
    totals: Vec<f32>,
}

/// `children`, as drawn, of `stack`, a row with `fit` in `style`.
pub(super) fn row(
    stack: &Stack,
    fit: RowFit,
    children: Vec<AnyElement>,
    style: &moonframe_core::Style,
) -> AnyElement {
    // A child still leaving is drawn too, and then they are not in step.
    let grows = if children.len() == stack.children.len() {
        stack.children.iter().map(grows).collect()
    } else {
        Vec::new()
    };
    let gap = stack.frame.gap.map_or_else(
        || style.gap.unwrap_or(Space::Normal.pixels()),
        Space::pixels,
    );
    FitRow {
        fit,
        children,
        grows,
        gap: crate::zoom::px(gap),
        align: match stack.align {
            Align::Stretch => AlignItems::Stretch,
            Align::Start => AlignItems::FlexStart,
            Align::Center => AlignItems::Center,
            Align::End => AlignItems::FlexEnd,
        },
        justify: stack.justify,
    }
    .into_any_element()
}

fn grows(node: &Node) -> bool {
    match node {
        Node::Spacer => true,
        Node::Stack(stack) => stack.frame.grow,
        _ => false,
    }
}

impl FitRow {
    /// `child` in a box, for its size to be asked or given.
    fn boxed(
        &self,
        child: LayoutId,
        size: Size<Length>,
        window: &mut Window,
        cx: &mut App,
    ) -> LayoutId {
        let style = Style {
            display: Display::Flex,
            align_items: Some(self.align),
            size,
            ..Style::default()
        };
        window.request_layout(style, [child], cx)
    }

    /// Which children to draw, and each one's width.
    fn chosen(&self, measured: &Measured, room: f32) -> Vec<(usize, f32)> {
        if self.children.is_empty() {
            return Vec::new();
        }
        let stage = first_within(&measured.totals, room);
        if self.fit == RowFit::One {
            return vec![(stage, measured.totals[stage].min(room))];
        }
        let mut widths = measured.sizes.stages().swap_remove(stage);
        let left = (room - measured.totals[stage]).max(0.);
        let growing = |index: &usize| self.grows.get(*index).copied().unwrap_or(false);
        let count = (0..widths.len()).filter(growing).count();
        for index in (0..widths.len()).filter(growing) {
            widths[index] += left / count as f32;
        }
        widths.into_iter().enumerate().collect()
    }
}

impl Element for FitRow {
    type PrepaintState = Vec<usize>;
    type RequestLayoutState = Measured;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Measured) {
        let mut sizes = Sizes {
            children: Vec::with_capacity(self.children.len()),
            gap: self.gap.into(),
        };
        let mut ids = Vec::with_capacity(self.children.len());
        let mut height = px(0.);
        for index in 0..self.children.len() {
            INSIDE.with_borrow_mut(|inside| inside.push(Vec::new()));
            let id = self.children[index].request_layout(window, cx);
            let inside = INSIDE.with_borrow_mut(Vec::pop).unwrap_or_default();
            let natural = self.boxed(id, Size::auto(), window, cx);
            window.compute_layout(
                natural,
                size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                cx,
            );
            let natural = window.layout_bounds(natural).size;
            height = height.max(natural.height);
            sizes.children.push(steps(natural.width.into(), &inside));
            ids.push(id);
        }
        let totals = sizes.totals(self.fit);
        INSIDE.with_borrow_mut(|inside| {
            if let Some(around) = inside.last_mut() {
                around.push(totals.clone());
            }
        });
        let widest = px(totals.first().copied().unwrap_or_default());
        let narrowest = px(totals.last().copied().unwrap_or_default());
        let style = Style {
            flex_grow: 1.,
            flex_shrink: 1.,
            min_size: size(px(0.).into(), px(0.).into()),
            ..Style::default()
        };
        let id = window.request_measured_layout(style, move |known, available, _, _| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(room) => widest.min(room),
                AvailableSpace::MinContent => narrowest,
                AvailableSpace::MaxContent => widest,
            });
            size(width, known.height.unwrap_or(height))
        });
        (id, Measured { ids, sizes, totals })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        measured: &mut Measured,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<usize> {
        let room: f32 = bounds.size.width.into();
        let chosen = self.chosen(measured, room);
        let widths: Vec<f32> = chosen.iter().map(|(_, width)| *width).collect();
        let left = (room - measured.sizes.total(&widths)).max(0.);
        let gaps = widths.len().saturating_sub(1);
        let (mut x, between) = match self.justify {
            Justify::Start => (0., 0.),
            Justify::Center => (left / 2., 0.),
            Justify::End => (left, 0.),
            Justify::Between if gaps > 0 => (0., left / gaps as f32),
            Justify::Between => (0., 0.),
        };
        // Only a last version wider than the row is cut.
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (index, width) in &chosen {
                let wide = size(px(*width).into(), bounds.size.height.into());
                let given = self.boxed(measured.ids[*index], wide, window, cx);
                window.compute_layout(
                    given,
                    size(
                        AvailableSpace::Definite(px(*width)),
                        AvailableSpace::Definite(bounds.size.height),
                    ),
                    cx,
                );
                let origin = bounds.origin + point(px(x), px(0.));
                let child = &mut self.children[*index];
                window.with_absolute_element_offset(origin, |window| child.prepaint(window, cx));
                x += width + measured.sizes.gap + between;
            }
        });
        chosen.into_iter().map(|(index, _)| index).collect()
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Measured,
        chosen: &mut Vec<usize>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for index in chosen.iter() {
                self.children[*index].paint(window, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{RowFit, Sizes, first_within, steps};

    #[test]
    fn the_last_gives_way_first_and_then_leaves() {
        let sizes = Sizes {
            children: vec![vec![100., 40.], vec![50.], vec![80., 30., 10.]],
            gap: 10.,
        };
        assert_eq!(sizes.totals(RowFit::All), [
            250., 200., 180., 120., 100., 40.
        ]);
        let stages = sizes.stages();
        assert_eq!(stages[1], [100., 50., 30.]);
        assert_eq!(stages[3], [40., 50., 10.]);
        assert_eq!(stages[5], [40.]);
    }

    #[test]
    fn the_widest_that_fits_shows_else_the_narrowest() {
        let totals = [250., 200., 40.];
        assert_eq!(first_within(&totals, 300.), 0);
        assert_eq!(first_within(&totals, 249.5), 0);
        assert_eq!(first_within(&totals, 249.), 1);
        assert_eq!(first_within(&totals, 10.), 2);
    }

    #[test]
    fn a_child_is_as_narrow_as_what_fits_inside_it() {
        // 16 of padding around a row of three versions, one no narrower.
        assert_eq!(steps(116., &[vec![100., 60., 60., 20.]]), [116., 76., 36.]);
        assert_eq!(steps(50., &[]), [50.]);
    }
}
