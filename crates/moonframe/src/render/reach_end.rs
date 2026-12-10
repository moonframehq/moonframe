//! `reach_end`: a scrolling row, column, pane or list asks its mod for more
//! as its end comes within reach (a notes page loading older entries as the
//! reader scrolls down). It asks once, and again only once its content grew
//! (the page arrived) or the reader scrolled out of reach and came back. A
//! box whose content is shorter than itself is at its end, so a first page
//! that does not fill it asks for the next.
//!
//! It only reads where the box laid out and scrolled, in a box of no size
//! drawn last among its children, so it moves nothing and waits on nothing:
//! the message goes out after the frame, as `at_end`'s does.

use {
    super::{Cx, Painter, Place, pointer::Sender},
    crate::zoom,
    gpui_kit::*,
    moonframe_core::{Node, ReachEnd, Slot, Workspace},
    std::{cell::RefCell, collections::HashMap},
};

/// How far past `within` the reader scrolls before coming back asks again,
/// so a trackpad resting on the edge does not ask on every wobble.
const SLACK: f32 = 24.;

thread_local! {
    /// Each box's last reading, by its window and place.
    static REACHED: RefCell<HashMap<String, Reached>> = RefCell::new(HashMap::new());
}

/// How a scrolling box's content length along its axis is measured, apart
/// from the viewport's size.
#[derive(Clone, Copy)]
pub(super) enum ContentLength {
    /// From the laid-out bounds of its first `count` children (stacks and
    /// panes, before their scrollbars and zero-sized readers).
    Children(usize),
    /// Known upfront in the mod's pixels (a virtualized list's total row
    /// height).
    Fixed(f32),
}

/// How long a box's content is, and how many items it holds: either one
/// growing is a new page, even while it all still fits.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Content {
    /// Along the axis, in the mod's pixels, measured from the content itself
    /// rather than `viewport + max`.
    length: f32,
    items: usize,
}

/// What a box showed as it laid out, in the mod's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    /// Between the far edge of what shows and the content's end.
    left: f32,
    /// How near counts as within reach.
    within: f32,
    /// The box's own size along the axis.
    viewport: f32,
    /// How far the box can scroll along the axis (`0` while it fits).
    max: f32,
    content: Content,
}

/// What a box last asked at.
#[derive(Clone, Copy, Debug)]
struct Asked {
    content: Content,
    viewport: f32,
}

/// What a box last did.
#[derive(Clone, Copy, Debug)]
struct Reached {
    /// The content as it asked, made smaller as it shrinks; `None` while it
    /// may ask.
    asked: Option<Asked>,
    /// The window frame it was last drawn in.
    frame: u64,
}

/// Whether the box `key`, drawn in window frame `frame` and showing `seen`,
/// asks for more now. One missing from the frame before is drawn anew, and
/// may ask at once.
fn reaches(key: &str, frame: u64, seen: Seen) -> bool {
    REACHED.with_borrow_mut(|reached| {
        let last = reached
            .get(key)
            .filter(|last| frame == 0 || last.frame + 1 >= frame);
        let mut asked = last.and_then(|last| last.asked);
        if let Some(last) = &mut asked {
            let away = seen.left > seen.within + SLACK;
            // While content fits (`max <= 0.5`), a filling child (`grow = true`)
            // stretches along with a taller viewport; do not count that stretch
            // as new content.
            let stretch = if seen.max <= 0.5 {
                (seen.viewport - last.viewport).max(0.)
            } else {
                0.
            };
            let grew = seen.content.length > last.content.length + stretch + 0.5
                || seen.content.items > last.content.items;
            if away || grew {
                asked = None;
            } else {
                // Shrunk (a filter, a page dropped): growing back is new.
                // When the viewport grew while fitting, follow any stretch up
                // to `stretch` so later real content growth still counts.
                if seen.content.length < last.content.length {
                    last.content.length = seen.content.length;
                } else if stretch > 0. {
                    last.content.length = seen.content.length.min(last.content.length + stretch);
                }
                last.content.items = last.content.items.min(seen.content.items);
                last.viewport = seen.viewport;
            }
        }
        let asks = asked.is_none() && seen.left <= seen.within;
        if asks {
            asked = Some(Asked {
                content: seen.content,
                viewport: seen.viewport,
            });
        }
        reached.insert(key.to_owned(), Reached { asked, frame });
        asks
    })
}

/// What a box scrolled `offset` (GPUI's, at or below zero) of `max`, `bounds`
/// big, shows along its axis (`x` when it scrolls only sideways), whose
/// content is `length` long and holds `items`.
fn seen(
    reach: &ReachEnd,
    x: bool,
    handle: (Point<Pixels>, Point<Pixels>, Bounds<Pixels>),
    length: f32,
    items: usize,
) -> Option<Seen> {
    let (offset, max, bounds) = handle;
    let (offset, max, size) = if x {
        (offset.x, max.x, bounds.size.width)
    } else {
        (offset.y, max.y, bounds.size.height)
    };
    let (offset, max, size) = (
        zoom::unscaled(-offset).max(0.),
        zoom::unscaled(max).max(0.),
        zoom::unscaled(size),
    );
    // Not laid out, or hidden: nothing shows to reach.
    if size <= 0. {
        return None;
    }
    Some(Seen {
        left: (max - offset).max(0.),
        within: reach.within.unwrap_or(size),
        viewport: size,
        max,
        content: Content { length, items },
    })
}

/// How long `handle`'s first `count` children span along the axis, in the
/// mod's pixels: independent of the viewport's size when the content fits.
fn span(handle: &ScrollHandle, x: bool, count: usize) -> f32 {
    let mut bounds: Option<(Pixels, Pixels)> = None;
    for index in 0..count {
        let Some(item) = handle.bounds_for_item(index) else {
            continue;
        };
        let (near, far) = if x {
            (item.left(), item.right())
        } else {
            (item.top(), item.bottom())
        };
        bounds = Some(match bounds {
            Some((min, max)) => (min.min(near), max.max(far)),
            None => (near, far),
        });
    }
    match bounds {
        Some((min, max)) => zoom::unscaled((max - min).max(px(0.))),
        None => 0.,
    }
}

/// How many items `nodes` hold, counting into rows, columns, panels, splits,
/// lists, mounts, instances and regions: what a new page adds, however deep
/// it lands.
pub(super) fn items<'w>(nodes: &'w [Node], painter: &Painter<'w, '_>, owner: &'w str) -> usize {
    let mut mounted = painter.mounted.clone();
    let mut visited = 0;
    count_nodes(nodes, painter.workspace, owner, &mut mounted, &mut visited)
}

fn count_nodes<'w>(
    nodes: &'w [Node],
    workspace: &'w Workspace,
    owner: &'w str,
    mounted: &mut Vec<&'w str>,
    visited: &mut usize,
) -> usize {
    let mut total = 0;
    for node in nodes {
        if *visited >= super::MAX_DRAWN {
            break;
        }
        total += count_node(node, workspace, owner, mounted, visited);
    }
    total
}

fn count_slot<'w>(
    name: &'w str,
    workspace: &'w Workspace,
    mounted: &mut Vec<&'w str>,
    visited: &mut usize,
) -> usize {
    if mounted.contains(&name) || mounted.len() >= super::MAX_MOUNTS {
        return 0;
    }
    let Some(view) = workspace.slot(name).and_then(Slot::view) else {
        return 0;
    };
    mounted.push(name);
    let count = count_node(view, workspace, name, mounted, visited);
    mounted.pop();
    count
}

fn count_node<'w>(
    node: &'w Node,
    workspace: &'w Workspace,
    owner: &'w str,
    mounted: &mut Vec<&'w str>,
    visited: &mut usize,
) -> usize {
    if *visited >= super::MAX_DRAWN {
        return 0;
    }
    *visited += 1;
    match node {
        Node::Stack(stack) => 1 + count_nodes(&stack.children, workspace, owner, mounted, visited),
        Node::Panel(panel) => 1 + count_nodes(&panel.children, workspace, owner, mounted, visited),
        Node::Split(split) => {
            1 + split
                .panes
                .iter()
                .filter(|pane| !pane.asleep())
                .map(|pane| count_nodes(&pane.children, workspace, owner, mounted, visited))
                .sum::<usize>()
        },
        Node::List(list) => 1 + list.count,
        Node::Popover(popover) => {
            1 + count_nodes(&popover.anchor, workspace, owner, mounted, visited)
        },
        Node::Mount(name) => {
            if name == moonframe_core::DEVTOOLS
                || (name == moonframe_core::DEVTOOLS_ACTIVITY && owner != moonframe_core::DEVTOOLS)
            {
                1
            } else {
                1 + count_slot(name, workspace, mounted, visited)
            }
        },
        Node::Instance(instance) => match workspace.instance(owner, instance) {
            Some((key, _)) => 1 + count_slot(key, workspace, mounted, visited),
            None => 1,
        },
        Node::Region(region) => {
            1 + workspace
                .region(&region.name)
                .into_iter()
                .map(|member| 1 + count_slot(member, workspace, mounted, visited))
                .sum::<usize>()
        },
        _ => 1,
    }
}

/// A box of no size, last among a scrolling box's children, that reads
/// `handle` once the box has laid out and scrolled along `axes` (`(x, y)`)
/// and sends `reach`'s message when its end comes within reach.
#[allow(clippy::too_many_arguments)]
pub(super) fn reader(
    reach: &ReachEnd,
    axes: (bool, bool),
    handle: &ScrollHandle,
    length: ContentLength,
    items: usize,
    painter: &Painter<'_, '_>,
    place: &Place<'_>,
    cx: Cx,
) -> Option<AnyElement> {
    if painter.preview {
        return None;
    }
    let key = format!("{:?}/{}", painter.window, place.path);
    let frame = painter.frame;
    let sender = Sender {
        app: cx.entity().downgrade(),
        owner: place.owner.to_owned(),
        to: reach.to.clone(),
    };
    let reach = reach.clone();
    let x = axes.0 && !axes.1;
    let handle = handle.clone();
    let element = canvas(
        move |_, window, cx| {
            let read = (handle.offset(), handle.max_offset(), handle.bounds());
            let length = match length {
                ContentLength::Children(count) => span(&handle, x, count),
                ContentLength::Fixed(length) => length,
            };
            let Some(seen) = seen(&reach, x, read, length, items) else {
                return;
            };
            if reaches(&key, frame, seen) {
                let msg = reach.msg;
                window.defer(cx, move |window, cx| sender.send(msg, window, cx));
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_0();
    Some(element.into_any_element())
}

#[cfg(test)]
mod tests {
    use {
        super::{Content, Seen, reaches},
        gpui_kit::{Bounds, point, px, size},
        moonframe_core::{Data, ReachEnd},
    };

    /// A box 400 tall within 100 of its end, `left` from it, `length` long
    /// with `items`.
    fn at(left: f32, length: f32, items: usize) -> Seen {
        sized(400., left, length, items)
    }

    /// A box `viewport` tall within 100 of its end, `left` from it, `length`
    /// long with `items`.
    fn sized(viewport: f32, left: f32, length: f32, items: usize) -> Seen {
        Seen {
            left,
            within: 100.,
            viewport,
            max: (length - viewport).max(0.),
            content: Content { length, items },
        }
    }

    /// The frames in which `key` asks, reading `seen` one per frame.
    fn asks(key: &str, seen: &[Seen]) -> Vec<u64> {
        (1..)
            .zip(seen)
            .filter(|(frame, seen)| reaches(key, *frame, **seen))
            .map(|(frame, _)| frame)
            .collect()
    }

    #[test]
    fn asks_once_as_the_end_comes_within_reach_and_not_every_frame() {
        let seen = [
            at(900., 1300., 10),
            at(500., 1300., 10),
            at(90., 1300., 10),
            at(40., 1300., 10),
            at(0., 1300., 10),
            at(0., 1300., 10),
        ];
        assert_eq!(asks("once", &seen), [3]);
    }

    #[test]
    fn asks_again_once_a_page_arrived_while_still_in_reach() {
        let seen = [
            at(0., 1300., 10),
            at(0., 1300., 10),
            // The page arrives: more items, a longer content.
            at(80., 1700., 20),
            at(80., 1700., 20),
            // One that fills the box takes the end out of reach.
            at(500., 2100., 30),
        ];
        assert_eq!(asks("page", &seen), [1, 3]);
    }

    #[test]
    fn asks_again_only_after_scrolling_out_of_reach_and_back() {
        let seen = [
            at(50., 1300., 10),
            // Just past `within`, inside the slack: still the same visit.
            at(110., 1300., 10),
            at(50., 1300., 10),
            // Well away, then back.
            at(400., 1300., 10),
            at(60., 1300., 10),
        ];
        assert_eq!(asks("away", &seen), [1, 5]);
    }

    #[test]
    fn content_shorter_than_the_box_asks_and_asks_again_as_it_grows() {
        // Nothing to scroll: the end shows. Five rows, then ten, still short.
        let seen = [at(0., 400., 5), at(0., 400., 5), at(0., 400., 10)];
        assert_eq!(asks("short", &seen), [1, 3]);
    }

    #[test]
    fn an_item_growing_inside_what_already_fits_counts_as_growing() {
        // A pane whose column fills it: the length stays, the items grow.
        let seen = [at(0., 400., 3), at(0., 400., 3), at(0., 400., 7)];
        assert_eq!(asks("deep", &seen), [1, 3]);
    }

    #[test]
    fn shrinking_then_growing_back_is_a_new_page() {
        let seen = [
            at(0., 1300., 10),
            at(0., 900., 6),
            at(0., 1300., 10),
            at(0., 1300., 10),
        ];
        assert_eq!(asks("shrunk", &seen), [1, 3]);
    }

    #[test]
    fn a_box_drawn_anew_asks_again() {
        assert!(reaches("anew", 1, at(0., 400., 5)));
        assert!(!reaches("anew", 2, at(0., 400., 5)));
        // Not drawn in frames 3 and 4.
        assert!(reaches("anew", 5, at(0., 400., 5)));
    }

    #[test]
    fn resizing_short_content_does_not_repeat_requests() {
        // Short content (120 px) stays 120 px as the viewport grows taller;
        // once a real page later grows the content, it asks again.
        let seen = [
            sized(200., 0., 120., 3),
            sized(260., 0., 120., 3),
            sized(340., 0., 120., 3),
            sized(420., 0., 120., 3),
            sized(420., 0., 220., 3),
        ];
        assert_eq!(asks("resize-short", &seen), [1, 5]);
    }

    #[test]
    fn resizing_a_filling_child_does_not_repeat_requests() {
        // A `grow = true` column stretches with a taller viewport (here with
        // 32 px padding) while still fitting: growing and shrinking the
        // window asks nothing more, until new content arrives.
        let seen = [
            sized(400., 0., 368., 4),
            sized(460., 0., 428., 4),
            sized(520., 0., 488., 4),
            sized(400., 0., 368., 4),
            sized(500., 0., 468., 4),
            sized(500., 0., 468., 7),
        ];
        assert_eq!(asks("resize-grow", &seen), [1, 6]);
    }

    #[test]
    fn resizing_past_overflow_does_not_repeat_requests() {
        // Overflowing content (500 px) at its end, resized until it fits and
        // beyond: still the same content.
        let seen = [
            sized(200., 0., 500., 10),
            sized(350., 0., 500., 10),
            sized(500., 0., 500., 10),
            sized(620., 0., 500., 10),
        ];
        assert_eq!(asks("resize-past-overflow", &seen), [1]);
    }

    #[test]
    fn what_a_box_shows_reads_its_own_axis_and_defaults_to_a_screenful() {
        let reach = ReachEnd {
            msg: Data::from("more"),
            to: None,
            within: None,
        };
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(400.)));
        let read = (point(px(0.), px(-100.)), point(px(50.), px(600.)), bounds);
        let down = super::seen(&reach, false, read, 1000., 4);
        assert_eq!(
            down,
            Some(Seen {
                left: 500.,
                within: 400.,
                viewport: 400.,
                max: 600.,
                content: Content {
                    length: 1000.,
                    items: 4
                },
            })
        );
        let across = super::seen(&reach, true, read, 350., 4);
        assert_eq!(
            across.map(|seen| (seen.left, seen.within, seen.viewport, seen.content.length)),
            Some((50., 300., 300., 350.))
        );
        // Short content keeps its own length even when the viewport is taller.
        let short_bounds = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(500.)));
        let short_read = (point(px(0.), px(0.)), point(px(0.), px(0.)), short_bounds);
        assert_eq!(
            super::seen(&reach, false, short_read, 120., 3).map(|seen| (
                seen.viewport,
                seen.max,
                seen.content.length
            )),
            Some((500., 0., 120.))
        );
        let within = ReachEnd {
            within: Some(120.),
            ..reach.clone()
        };
        assert_eq!(
            super::seen(&within, false, read, 1000., 4).map(|seen| seen.within),
            Some(120.)
        );
        // A box with no size yet (hidden, or not laid out) shows nothing.
        let hidden = Bounds::new(point(px(0.), px(0.)), size(px(0.), px(0.)));
        let read = (point(px(0.), px(0.)), point(px(0.), px(0.)), hidden);
        assert_eq!(super::seen(&reach, false, read, 0., 0), None);
    }
}
