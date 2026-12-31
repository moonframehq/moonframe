//! On-demand layout constraint math explaining why an inspected element
//! received its allocated size (parent available space, padding, gap, sibling
//! allocation, requested/min/max/flex sizing, and provable clamp reason).
//!
//! Pure on-demand computation: never invoked on normal frames when inspection
//! is off. Never guesses: `clamped_by` is set only when provably supported by
//! observed bounds and declared constraints.

use {
    crate::{
        Align, Border, Data, Direction, Frame, LayoutObservation, Node, Pane, Part, Rules, Sides,
        Space, Style, Stylesheet,
    },
    std::fmt::Write as _,
};

/// Pixel tolerance when comparing observed allocated bounds against declared
/// constraints or parent available space (absorbs subpixel layout rounding).
const CLAMP_EPS: f32 = 0.75;

/// On-demand layout constraint explanation for a single inspected element.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutConstraints {
    /// Observed parent layout bounds `[x, y, width, height]` in logical pixels.
    pub parent_bounds: Option<[f32; 4]>,
    /// Parent available interior `[width, height]` after parent padding (and border inset).
    pub parent_available: Option<[f32; 2]>,
    /// Parent flex/layout direction (`"row"` or `"column"`).
    pub parent_direction: Option<&'static str>,
    /// Parent resolved padding `[top, right, bottom, left]` in pixels.
    pub parent_padding: Option<[f32; 4]>,
    /// Parent resolved gap between children in pixels.
    pub parent_gap: Option<f32>,
    /// Count of other flow siblings sharing the same parent (total children = `sibling_count + 1`).
    pub sibling_count: Option<usize>,
    /// Sum of other flow siblings' allocated sizes along the parent's main axis.
    pub sibling_main_sum: Option<f32>,
    /// Element's requested width in pixels (element prop or resolved style).
    pub requested_width: Option<f32>,
    /// Element's requested height in pixels (element prop or resolved style).
    pub requested_height: Option<f32>,
    /// Element's declared minimum width in pixels.
    pub min_width: Option<f32>,
    /// Element's declared maximum width in pixels.
    pub max_width: Option<f32>,
    /// Element's declared minimum height in pixels.
    pub min_height: Option<f32>,
    /// Element's declared maximum height in pixels.
    pub max_height: Option<f32>,
    /// Element's flex grow factor (`1.0` when `grow = true`, `0.0` when `grow = false`).
    pub flex: Option<f32>,
    /// Whether the element allows flex shrinking (`Frame::shrink`).
    pub shrink: Option<bool>,
    /// Provably observed reason the allocated size hit a bound or differed from
    /// requested sizing (`"min_width"`, `"max_width"`, `"min_height"`,
    /// `"max_height"`, `"parent_bound"`, `"flex_shrink"`), or `None` when not
    /// provable from the observed numbers.
    pub clamped_by: Option<&'static str>,
}

impl LayoutConstraints {
    /// Whether renderer-observed parent geometry is present (required before
    /// `"layout_constraints"` can be removed from `unknown`).
    pub fn has_observed_geometry(&self) -> bool {
        self.parent_bounds.is_some() || self.parent_available.is_some()
    }

    /// Whether every field is unset.
    pub fn is_empty(&self) -> bool {
        self.parent_bounds.is_none()
            && self.parent_available.is_none()
            && self.parent_direction.is_none()
            && self.parent_padding.is_none()
            && self.parent_gap.is_none()
            && self.sibling_count.is_none()
            && self.sibling_main_sum.is_none()
            && self.requested_width.is_none()
            && self.requested_height.is_none()
            && self.min_width.is_none()
            && self.max_width.is_none()
            && self.min_height.is_none()
            && self.max_height.is_none()
            && self.flex.is_none()
            && self.shrink.is_none()
            && self.clamped_by.is_none()
    }

    /// Structured data payload for causal inspection reports.
    pub fn data(&self) -> Data {
        let mut fields = Vec::with_capacity(16);
        if let Some([x, y, w, h]) = self.parent_bounds {
            fields.push((
                "parent_bounds",
                Data::map([
                    ("x", rounded(x)),
                    ("y", rounded(y)),
                    ("width", rounded(w)),
                    ("height", rounded(h)),
                ]),
            ));
        }
        if let Some([w, h]) = self.parent_available {
            fields.push((
                "parent_available",
                Data::map([("width", rounded(w)), ("height", rounded(h))]),
            ));
        }
        if let Some(dir) = self.parent_direction {
            fields.push(("parent_direction", Data::from(dir)));
        }
        if let Some([top, right, bottom, left]) = self.parent_padding {
            fields.push((
                "parent_padding",
                Data::map([
                    ("top", rounded(top)),
                    ("right", rounded(right)),
                    ("bottom", rounded(bottom)),
                    ("left", rounded(left)),
                ]),
            ));
        }
        if let Some(gap) = self.parent_gap {
            fields.push(("parent_gap", rounded(gap)));
        }
        if let Some(count) = self.sibling_count {
            fields.push((
                "sibling_count",
                Data::Integer(i64::try_from(count).unwrap_or(i64::MAX)),
            ));
        }
        if let Some(sum) = self.sibling_main_sum {
            fields.push(("sibling_main_sum", rounded(sum)));
        }
        if let Some(w) = self.requested_width {
            fields.push(("requested_width", rounded(w)));
        }
        if let Some(h) = self.requested_height {
            fields.push(("requested_height", rounded(h)));
        }
        if let Some(min_w) = self.min_width {
            fields.push(("min_width", rounded(min_w)));
        }
        if let Some(max_w) = self.max_width {
            fields.push(("max_width", rounded(max_w)));
        }
        if let Some(min_h) = self.min_height {
            fields.push(("min_height", rounded(min_h)));
        }
        if let Some(max_h) = self.max_height {
            fields.push(("max_height", rounded(max_h)));
        }
        if let Some(flex) = self.flex {
            fields.push(("flex", rounded(flex)));
        }
        if let Some(shrink) = self.shrink {
            fields.push(("shrink", Data::Bool(shrink)));
        }
        if let Some(reason) = self.clamped_by {
            fields.push(("clamped_by", Data::from(reason)));
        }
        Data::map(fields)
    }

    /// Concise human-readable summary line for pick reports.
    pub fn summary(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        if let Some([_, _, pw, ph]) = self.parent_bounds {
            let mut p = format!("parent {pw:.0}×{ph:.0} px");
            if let Some([aw, ah]) = self.parent_available {
                let _ = write!(p, " (avail {aw:.0}×{ah:.0}");
                if let Some(dir) = self.parent_direction {
                    let _ = write!(p, ", {dir}");
                }
                if let Some(gap) = self.parent_gap
                    && gap > 0.0
                {
                    let _ = write!(p, ", gap {gap:.0}");
                }
                p.push(')');
            }
            parts.push(p);
        }
        if let Some(count) = self.sibling_count {
            match self.sibling_main_sum {
                Some(sum) if count > 0 => {
                    parts.push(format!("{count} sibling(s) ({sum:.0} px)"));
                },
                _ => parts.push(format!("{count} sibling(s)")),
            }
        }
        if let Some(w) = self.requested_width {
            parts.push(format!("req_w {w:.0} px"));
        }
        if let Some(min_w) = self.min_width {
            parts.push(format!("min_w {min_w:.0} px"));
        }
        if let Some(max_w) = self.max_width {
            parts.push(format!("max_w {max_w:.0} px"));
        }
        if let Some(flex) = self.flex
            && flex > 0.0
        {
            parts.push(format!("flex {flex:.0}"));
        }
        if let Some(reason) = self.clamped_by {
            parts.push(format!("clamped by {reason}"));
        }
        (!parts.is_empty()).then(|| format!("constraints: {}", parts.join(", ")))
    }
}

/// Fuse renderer-observed parent/sibling geometry with declared `Node`,
/// parent container, and resolved stylesheet sizing to produce a complete
/// [`LayoutConstraints`] on demand.
pub(crate) fn fuse_layout_constraints(
    observed: Option<&LayoutObservation>,
    node: &Node,
    ancestors: &[&Node],
    sheet: &Stylesheet,
    local: &Rules,
) -> Option<LayoutConstraints> {
    let mut constraints = observed
        .and_then(|obs| obs.constraints.clone())
        .unwrap_or_default();

    let mut parent_border_inset = [0.0_f32; 4];
    let mut parent_align = None;
    let mut enclosing_pane: Option<(&Pane, Direction)> = None;

    if let Some(&parent) = ancestors.last() {
        apply_parent_node(
            parent,
            node,
            sheet,
            local,
            &mut constraints,
            &mut parent_border_inset,
            &mut parent_align,
            &mut enclosing_pane,
        );
    }

    if let Some([_, _, pw, ph]) = constraints.parent_bounds {
        let [pt, pr, pb, pl] = constraints.parent_padding.unwrap_or([0.0; 4]);
        let [bt, br, bb, bl] = parent_border_inset;
        let avail_w = (pw - pl - pr - bl - br).max(0.0);
        let avail_h = (ph - pt - pb - bt - bb).max(0.0);
        constraints.parent_available = Some([avail_w, avail_h]);
    }

    let resolved_style = resolve_node_style(node, sheet, local, observed.and_then(|o| o.focused));
    apply_element_constraints(
        node,
        resolved_style.as_ref(),
        enclosing_pane,
        &mut constraints,
    );

    if let Some(obs) = observed {
        let stretched_cross = is_cross_stretched(node, parent_align);
        constraints.clamped_by = detect_clamp(obs.bounds, &constraints, stretched_cross);
    } else {
        constraints.clamped_by = None;
    }

    (!constraints.is_empty()).then_some(constraints)
}

#[allow(clippy::too_many_arguments)]
fn apply_parent_node<'a>(
    parent: &'a Node,
    child: &Node,
    sheet: &Stylesheet,
    local: &Rules,
    out: &mut LayoutConstraints,
    border_inset: &mut [f32; 4],
    parent_align: &mut Option<Align>,
    enclosing_pane: &mut Option<(&'a Pane, Direction)>,
) {
    match parent {
        Node::Stack(stack) => {
            out.parent_direction = Some(stack.direction.name());
            *parent_align = Some(stack.align);
            let part = match stack.direction {
                Direction::Row => Part::Row,
                Direction::Column => Part::Column,
            };
            let style = sheet
                .resolve_in(part, &stack.look, parent.style_states(None), local)
                .base;
            out.parent_padding = Some(resolve_padding(stack.frame.padding, style.padding, 0.0));
            out.parent_gap = Some(
                stack
                    .frame
                    .gap
                    .map(Space::pixels)
                    .or(style.gap)
                    .unwrap_or(Space::Normal.pixels()),
            );
            *border_inset = border_edges(stack.frame.border.or(style.border));
        },
        Node::Panel(panel) => {
            out.parent_direction = Some(Direction::Column.name());
            *parent_align = Some(Align::Stretch);
            let style = sheet
                .resolve_in(Part::Panel, &panel.look, parent.style_states(None), local)
                .base;
            out.parent_padding = Some(resolve_padding(
                panel.frame.padding,
                style.padding,
                Space::Normal.pixels(),
            ));
            out.parent_gap = Some(
                panel
                    .frame
                    .gap
                    .map(Space::pixels)
                    .or(style.gap)
                    .unwrap_or(Space::Normal.pixels()),
            );
            *border_inset = border_edges(panel.frame.border.or(style.border));
        },
        Node::List(list) => {
            out.parent_direction = Some(Direction::Column.name());
            *parent_align = Some(Align::Stretch);
            let style = sheet
                .resolve_in(Part::List, &list.look, parent.style_states(None), local)
                .base;
            out.parent_padding = Some(resolve_padding(list.frame.padding, style.padding, 0.0));
            out.parent_gap = Some(
                list.frame
                    .gap
                    .map(Space::pixels)
                    .or(style.gap)
                    .unwrap_or(0.0),
            );
            *border_inset = border_edges(list.frame.border.or(style.border));
        },
        Node::Split(split) => {
            out.parent_direction = Some(split.direction.name());
            *parent_align = Some(Align::Stretch);
            out.parent_gap = Some(if split.divider {
                1.0
            } else {
                0.0
            });
            for pane in &split.panes {
                if pane.children.iter().any(|c| std::ptr::eq(c, child)) {
                    *enclosing_pane = Some((pane, split.direction));
                    let style = sheet
                        .resolve_in(Part::Pane, &pane.look, Default::default(), local)
                        .base;
                    out.parent_padding =
                        Some(resolve_padding(pane.frame.padding, style.padding, 0.0));
                    *border_inset = border_edges(pane.frame.border.or(style.border));
                    break;
                }
            }
        },
        _ => {},
    }
}

fn resolve_node_style(
    node: &Node,
    sheet: &Stylesheet,
    local: &Rules,
    focused: Option<bool>,
) -> Option<Style> {
    let part = node.style_part()?;
    let look = node.style_look()?;
    Some(
        sheet
            .resolve_in(part, look, node.style_states(focused), local)
            .base,
    )
}

fn apply_frame_constraints(frame: &Frame, style: Option<&Style>, out: &mut LayoutConstraints) {
    out.requested_width = frame.width.or_else(|| style.and_then(|s| s.width));
    out.requested_height = frame.height.or_else(|| style.and_then(|s| s.height));
    out.max_width = frame.max_width;
    out.max_height = frame.max_height;
    out.flex = Some(if frame.grow {
        1.0
    } else {
        0.0
    });
    out.shrink = Some(frame.shrink);
}

fn apply_element_constraints(
    node: &Node,
    style: Option<&Style>,
    enclosing_pane: Option<(&Pane, Direction)>,
    out: &mut LayoutConstraints,
) {
    match node {
        Node::Stack(stack) => apply_frame_constraints(&stack.frame, style, out),
        Node::Panel(panel) => apply_frame_constraints(&panel.frame, style, out),
        Node::List(list) => apply_frame_constraints(&list.frame, style, out),
        Node::Image(image) => {
            out.requested_width = image.width.or_else(|| style.and_then(|s| s.width));
            out.requested_height = image.height.or_else(|| style.and_then(|s| s.height));
        },
        Node::Input(input) => {
            out.requested_width = input.width.or_else(|| style.and_then(|s| s.width));
            out.requested_height = style.and_then(|s| s.height);
            out.flex = Some(if input.grow {
                1.0
            } else {
                0.0
            });
        },
        Node::Line(line) => {
            out.requested_width = line.width.or_else(|| style.and_then(|s| s.width));
            out.requested_height = line.height.or_else(|| style.and_then(|s| s.height));
        },
        Node::Paths(paths) => {
            out.requested_width = paths.width.or_else(|| style.and_then(|s| s.width));
            out.requested_height = paths.height.or_else(|| style.and_then(|s| s.height));
        },
        Node::Cells(cells) => {
            out.requested_width = Some(cells.width());
            out.requested_height = Some(cells.height());
        },
        Node::Hatch(hatch) => {
            out.requested_width = hatch.width.or_else(|| style.and_then(|s| s.width));
            out.requested_height = hatch.height.or_else(|| style.and_then(|s| s.height));
            out.flex = Some(if hatch.grow {
                1.0
            } else {
                0.0
            });
        },
        Node::Progress(progress) => {
            out.requested_width = progress.width.or_else(|| style.and_then(|s| s.width));
            out.requested_height = progress.height.or_else(|| style.and_then(|s| s.height));
            out.flex = Some(if progress.grow {
                1.0
            } else {
                0.0
            });
        },
        Node::Markdown(md) => {
            out.requested_width = md.width.or_else(|| style.and_then(|s| s.width));
            out.requested_height = md.height.or_else(|| style.and_then(|s| s.height));
            out.max_width = md.max_width;
            out.flex = Some(if md.grow {
                1.0
            } else {
                0.0
            });
        },
        Node::Popover(popover) => {
            out.requested_width = popover.width.or_else(|| style.and_then(|s| s.width));
            out.requested_height = style.and_then(|s| s.height);
        },
        Node::Overlay(overlay) => {
            out.requested_width = overlay.width.or_else(|| style.and_then(|s| s.width));
            out.requested_height = overlay.height.or_else(|| style.and_then(|s| s.height));
        },
        Node::Spacer => {
            out.flex = Some(1.0);
        },
        _ => {
            if let Some(style) = style {
                out.requested_width = style.width;
                out.requested_height = style.height;
            }
        },
    }

    if let Some((pane, dir)) = enclosing_pane {
        match dir {
            Direction::Row => {
                out.min_width = out.min_width.or(pane.min);
                out.max_width = out.max_width.or(pane.max);
                if out.requested_width.is_none() {
                    out.requested_width = pane.size;
                }
            },
            Direction::Column => {
                out.min_height = out.min_height.or(pane.min);
                out.max_height = out.max_height.or(pane.max);
                if out.requested_height.is_none() {
                    out.requested_height = pane.size;
                }
            },
        }
    }
}

fn is_cross_stretched(node: &Node, parent_align: Option<Align>) -> bool {
    let frame = match node {
        Node::Stack(s) => Some(&s.frame),
        Node::Panel(p) => Some(&p.frame),
        Node::List(l) => Some(&l.frame),
        _ => None,
    };
    if let Some(frame) = frame {
        if frame.hug && frame.self_align.is_none() {
            return false;
        }
        if let Some(self_align) = frame.self_align {
            return self_align == Align::Stretch;
        }
    }
    matches!(parent_align, Some(Align::Stretch))
}

/// Detect a provable clamp reason strictly from observed allocated bounds and
/// resolved constraints. Returns `None` unless the numbers prove the clamp.
pub(crate) fn detect_clamp(
    bounds: [f32; 4],
    c: &LayoutConstraints,
    stretched_cross: bool,
) -> Option<&'static str> {
    let alloc_w = bounds[2];
    let alloc_h = bounds[3];
    if !alloc_w.is_finite() || !alloc_h.is_finite() {
        return None;
    }

    let is_row = c.parent_direction == Some("row");
    let is_col = c.parent_direction == Some("column");
    let grows = c.flex.is_some_and(|f| f > 0.0);
    let gaps_total = match (c.sibling_count, c.parent_gap) {
        (Some(n), Some(g)) if n > 0 && g.is_finite() => n as f32 * g,
        _ => 0.0,
    };
    let remaining_main = match (c.parent_available, c.sibling_main_sum) {
        (Some([aw, ah]), Some(sib_sum)) => {
            if is_row {
                Some((aw - sib_sum - gaps_total).max(0.0))
            } else if is_col {
                Some((ah - sib_sum - gaps_total).max(0.0))
            } else {
                None
            }
        },
        (Some([aw, ah]), None) if c.sibling_count == Some(0) => {
            if is_row {
                Some(aw)
            } else if is_col {
                Some(ah)
            } else {
                None
            }
        },
        _ => None,
    };

    // 1. Explicit max_width clamp: allocated width matches max_width AND demand exceeded it.
    if let Some(max_w) = c.max_width
        && (alloc_w - max_w).abs() <= CLAMP_EPS
    {
        let demanded_more = c.requested_width.is_some_and(|req| req > max_w + CLAMP_EPS)
            || (grows
                && is_row
                && remaining_main
                    .or(c.parent_available.map(|a| a[0]))
                    .is_some_and(|avail| avail > max_w + CLAMP_EPS))
            || (is_col
                && stretched_cross
                && c.parent_available
                    .is_some_and(|[aw, _]| aw > max_w + CLAMP_EPS));
        if demanded_more {
            return Some("max_width");
        }
    }

    // 2. Explicit min_width clamp.
    if let Some(min_w) = c.min_width
        && (alloc_w - min_w).abs() <= CLAMP_EPS
    {
        let squeezed_below = c.requested_width.is_some_and(|req| req < min_w - CLAMP_EPS)
            || (is_row && remaining_main.is_some_and(|rem| rem < min_w - CLAMP_EPS))
            || c.parent_available
                .is_some_and(|[aw, _]| aw < min_w - CLAMP_EPS);
        if squeezed_below {
            return Some("min_width");
        }
    }

    // 3. Explicit max_height clamp.
    if let Some(max_h) = c.max_height
        && (alloc_h - max_h).abs() <= CLAMP_EPS
    {
        let demanded_more = c
            .requested_height
            .is_some_and(|req| req > max_h + CLAMP_EPS)
            || (grows
                && is_col
                && remaining_main
                    .or(c.parent_available.map(|a| a[1]))
                    .is_some_and(|avail| avail > max_h + CLAMP_EPS))
            || (is_row
                && stretched_cross
                && c.parent_available
                    .is_some_and(|[_, ah]| ah > max_h + CLAMP_EPS));
        if demanded_more {
            return Some("max_height");
        }
    }

    // 4. Explicit min_height clamp.
    if let Some(min_h) = c.min_height
        && (alloc_h - min_h).abs() <= CLAMP_EPS
    {
        let squeezed_below = c
            .requested_height
            .is_some_and(|req| req < min_h - CLAMP_EPS)
            || (is_col && remaining_main.is_some_and(|rem| rem < min_h - CLAMP_EPS))
            || c.parent_available
                .is_some_and(|[_, ah]| ah < min_h - CLAMP_EPS);
        if squeezed_below {
            return Some("min_height");
        }
    }

    // 5. Flex shrink on main axis: siblings + requested main size overflowed parent available.
    if c.shrink != Some(false)
        && let (Some([aw, ah]), Some(sib_count), Some(sib_sum)) =
            (c.parent_available, c.sibling_count, c.sibling_main_sum)
        && sib_count > 0
    {
        if is_row
            && let Some(req_w) = c.requested_width
            && alloc_w < req_w - CLAMP_EPS
            && req_w + sib_sum + gaps_total > aw + CLAMP_EPS
        {
            return Some("flex_shrink");
        }
        if is_col
            && let Some(req_h) = c.requested_height
            && alloc_h < req_h - CLAMP_EPS
            && req_h + sib_sum + gaps_total > ah + CLAMP_EPS
        {
            return Some("flex_shrink");
        }
    }

    // 6. Parent bound: requested size exceeded parent available (and allocated hit parent available),
    //    or flex-grow filled exact remaining parent main-axis space.
    if let Some([aw, ah]) = c.parent_available {
        if let Some(req_w) = c.requested_width
            && req_w > aw + CLAMP_EPS
            && alloc_w < req_w - CLAMP_EPS
            && (alloc_w - aw).abs() <= CLAMP_EPS
        {
            return Some("parent_bound");
        }
        if let Some(req_h) = c.requested_height
            && req_h > ah + CLAMP_EPS
            && alloc_h < req_h - CLAMP_EPS
            && (alloc_h - ah).abs() <= CLAMP_EPS
        {
            return Some("parent_bound");
        }
        if grows && let Some(rem) = remaining_main {
            if is_row && alloc_w > CLAMP_EPS && (alloc_w - rem).abs() <= CLAMP_EPS {
                return Some("parent_bound");
            }
            if is_col && alloc_h > CLAMP_EPS && (alloc_h - rem).abs() <= CLAMP_EPS {
                return Some("parent_bound");
            }
        }
    }

    None
}

fn resolve_padding(
    frame_padding: Option<Space>,
    style_padding: Sides,
    default_px: f32,
) -> [f32; 4] {
    let given = frame_padding.map(Space::pixels);
    [
        given.or(style_padding.top).unwrap_or(default_px),
        given.or(style_padding.right).unwrap_or(default_px),
        given.or(style_padding.bottom).unwrap_or(default_px),
        given.or(style_padding.left).unwrap_or(default_px),
    ]
}

fn border_edges(border: Option<Border>) -> [f32; 4] {
    match border {
        Some(Border::All) => [1.0, 1.0, 1.0, 1.0],
        Some(Border::Top) => [1.0, 0.0, 0.0, 0.0],
        Some(Border::Right) => [0.0, 1.0, 0.0, 0.0],
        Some(Border::Bottom) => [0.0, 0.0, 1.0, 0.0],
        Some(Border::Left) => [0.0, 0.0, 0.0, 1.0],
        Some(Border::None) | None => [0.0; 4],
    }
}

fn rounded(value: f32) -> Data {
    if !value.is_finite() {
        return Data::Nil;
    }
    let scaled = (f64::from(value) * 100.0).round() / 100.0;
    if scaled.fract() == 0.0 {
        Data::Integer(scaled as i64)
    } else {
        Data::Number(scaled)
    }
}
