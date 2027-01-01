use {
    super::{painted::Painted, text},
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_core::{RevisionTimeline, TimelineLabels, TimelineSide},
};

/// The preview card a frame shows, and where the ruler left room for it.
#[derive(Clone, Copy)]
pub(super) struct Preview {
    index: usize,
    /// The card's edge beside the ticks.
    anchor: Pixels,
    y: Pixels,
    room: f32,
}

/// Paints the ticks and labels, and returns the card to paint over them.
pub(super) fn ruler(
    painted: &Painted,
    hovered: Option<usize>,
    area: Bounds<Pixels>,
    accent: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Option<Preview> {
    let (model, selected) = (painted.model(), painted.selected());
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let alpha = if model.disabled {
        0.4
    } else {
        1.0
    };
    let left = model.side == TimelineSide::Left;
    let edge = if left {
        area.left() + px(8.0)
    } else {
        area.right() - px(8.0)
    };
    let available = f32::from(area.size.width).max(0.0);
    let detail = match model.labels {
        TimelineLabels::None => None,
        TimelineLabels::Hover => hovered,
        TimelineLabels::Active | TimelineLabels::All => hovered.or(selected),
    };
    let detail_y = detail.and_then(|index| painted.tick_y(index));
    if painted.is_empty() {
        text::label(
            "No revisions",
            edge,
            area.center().y,
            available - 16.0,
            left,
            muted,
            window,
            cx,
        );
        return None;
    }
    let max_width = (available - 16.0).max(0.0);
    let mut last_label = -100.0;
    let mut preview = None;
    for (item, entry) in painted.entries() {
        let tick = item.tick;
        let chosen = selected == Some(tick.index);
        let hot = hovered == Some(tick.index);
        let width = item.width.min(max_width);
        let thickness = model.metrics.tick_height
            * (if chosen {
                2.0
            } else {
                1.0
            } + (model.metrics.magnification - 1.0) / 1.4 * tick.influence);
        let thickness = thickness.min(tick.slot * 0.8);
        let y = area.top() + px(tick.y);
        let color = if chosen {
            accent
        } else if hot {
            foreground
        } else {
            muted.opacity(0.35 + 0.55 * tick.influence)
        };
        let x = if left {
            edge
        } else {
            edge - px(width)
        };
        window.paint_quad(
            fill(
                Bounds::new(
                    point(x, y - px(thickness / 2.0)),
                    size(px(width), px(thickness)),
                ),
                color.opacity(alpha),
            )
            .corner_radii(px(1.0)),
        );
        let is_detail = detail == Some(tick.index);
        let clear = detail_y.is_none_or(|detail| (detail - tick.y).abs() > 36.0);
        let day_label = item.major
            && model.labels == TimelineLabels::All
            && clear
            && tick.y - last_label > 28.0;
        if !is_detail && !day_label {
            continue;
        }
        // Both detail lines must clear the longest neighbouring tick.
        let label_width = if is_detail && model.preview {
            painted.rail_width(available)
        } else if is_detail {
            painted.nearby_max_width(tick.y, 26.0, width)
        } else {
            width
        };
        let anchor = if left {
            edge + px(label_width + 12.0)
        } else {
            edge - px(label_width + 12.0)
        };
        let room = f32::from(if left {
            area.right() - anchor
        } else {
            anchor - area.left()
        }) - 6.0;
        let color = if chosen {
            accent
        } else {
            foreground
        }
        .opacity(alpha);
        if is_detail && model.preview {
            // A deferred card loses the scroll container's mask. Never draw
            // one for a tick that has scrolled out of view.
            if model.card_width.is_some() && !window.content_mask().bounds.contains(&point(edge, y))
            {
                continue;
            }
            preview = Some(Preview {
                index: tick.index,
                anchor,
                y,
                room,
            });
        } else {
            let day = entry.day.as_deref().filter(|_| model.dates);
            if let Some(day) = day {
                text::label(
                    day,
                    anchor,
                    y - px(if is_detail {
                        8.0
                    } else {
                        0.0
                    }),
                    room,
                    left,
                    color,
                    window,
                    cx,
                );
            }
            if is_detail {
                text::label(
                    &entry.label,
                    anchor,
                    y + px(if day.is_some() {
                        9.0
                    } else {
                        0.0
                    }),
                    room,
                    left,
                    muted.opacity(alpha),
                    window,
                    cx,
                );
            }
        }
        last_label = tick.y;
    }
    preview
}

/// Paints the card. It covers nearby labels, but never the rail. With a
/// `card_width` it takes that much of the window, whatever the ruler's own
/// width; else it stays inside the ruler's box.
pub(super) fn card(
    model: &RevisionTimeline,
    preview: Preview,
    area: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entry) = model.entries.get(preview.index) else {
        return;
    };
    let left = model.side == TimelineSide::Left;
    let width = match model.card_width {
        Some(wanted) => {
            let viewport = crate::render::confined::area(window);
            wanted.min(
                f32::from(if left {
                    viewport.right() - preview.anchor
                } else {
                    preview.anchor - viewport.left()
                }) - 6.0,
            )
        },
        None => preview.room.min(320.0),
    };
    text::card(
        entry,
        model.dates,
        model.summary_lines,
        model.emphasis,
        preview.anchor,
        preview.y,
        width,
        left,
        area,
        window,
        cx,
    );
}
