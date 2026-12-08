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
    moonframe_core::{Node, ReachEnd},
    std::{cell::RefCell, collections::HashMap},
};

/// How far past `within` the reader scrolls before coming back asks again,
/// so a trackpad resting on the edge does not ask on every wobble.
const SLACK: f32 = 24.;

thread_local! {
    /// Each box's last reading, by its window and place.
    static REACHED: RefCell<HashMap<String, Reached>> = RefCell::new(HashMap::new());
}

/// How long a box's content is, and how many items it holds: either one
/// growing is a new page, even while it all still fits.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Content {
    /// Along the axis, in the mod's pixels.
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
    content: Content,
}

/// What a box last did.
#[derive(Clone, Copy, Debug)]
struct Reached {
    /// The content as it asked, made smaller as it shrinks; `None` while it
    /// may ask.
    asked: Option<Content>,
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
        if let Some(content) = &mut asked {
            let away = seen.left > seen.within + SLACK;
            let grew =
                seen.content.length > content.length + 0.5 || seen.content.items > content.items;
            if away || grew {
                asked = None;
            } else {
                // Shrunk (a filter, a page dropped): growing back is new.
                content.length = content.length.min(seen.content.length);
                content.items = content.items.min(seen.content.items);
            }
        }
        let asks = asked.is_none() && seen.left <= seen.within;
        if asks {
            asked = Some(seen.content);
        }
        reached.insert(key.to_owned(), Reached { asked, frame });
        asks
    })
}

/// What a box scrolled `offset` (GPUI's, at or below zero) of `max`, `bounds`
/// big, shows along its axis (`x` when it scrolls only sideways), holding
/// `items`.
fn seen(
    reach: &ReachEnd,
    x: bool,
    handle: (Point<Pixels>, Point<Pixels>, Bounds<Pixels>),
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
        content: Content {
            length: size + max,
            items,
        },
    })
}

/// How many items `nodes` hold, counting into rows, columns, panels and
/// lists: what a new page adds, however deep it lands.
pub(super) fn items(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .map(|node| match node {
            Node::Stack(stack) => 1 + items(&stack.children),
            Node::Panel(panel) => 1 + items(&panel.children),
            Node::List(list) => 1 + list.count,
            _ => 1,
        })
        .sum()
}

/// A box of no size, last among a scrolling box's children, that reads
/// `handle` once the box has laid out and scrolled along `axes` (`(x, y)`)
/// and sends `reach`'s message when its end comes within reach.
pub(super) fn reader(
    reach: &ReachEnd,
    axes: (bool, bool),
    handle: &ScrollHandle,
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
            let Some(seen) = seen(&reach, x, read, items) else {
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
        Seen {
            left,
            within: 100.,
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
    fn what_a_box_shows_reads_its_own_axis_and_defaults_to_a_screenful() {
        let reach = ReachEnd {
            msg: Data::from("more"),
            to: None,
            within: None,
        };
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(400.)));
        let read = (point(px(0.), px(-100.)), point(px(50.), px(600.)), bounds);
        let down = super::seen(&reach, false, read, 4);
        assert_eq!(
            down,
            Some(Seen {
                left: 500.,
                within: 400.,
                content: Content {
                    length: 1000.,
                    items: 4
                },
            })
        );
        let across = super::seen(&reach, true, read, 4);
        assert_eq!(
            across.map(|seen| (seen.left, seen.within, seen.content.length)),
            Some((50., 300., 350.))
        );
        let within = ReachEnd {
            within: Some(120.),
            ..reach.clone()
        };
        assert_eq!(
            super::seen(&within, false, read, 4).map(|seen| seen.within),
            Some(120.)
        );
        // A box with no size yet (hidden, or not laid out) shows nothing.
        let hidden = Bounds::new(point(px(0.), px(0.)), size(px(0.), px(0.)));
        let read = (point(px(0.), px(0.)), point(px(0.), px(0.)), hidden);
        assert_eq!(super::seen(&reach, false, read, 0), None);
    }
}
