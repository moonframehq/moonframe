//! A `ui.list` whose rows are as tall as what they hold (`row_height =
//! { estimate = n }`): a chat's messages, wrapped text. As in every list,
//! only the rows around those showing are built and drawn, so any length
//! costs a screenful; here they stand one under another between two empty
//! boxes, as tall as the rows above and below them.
//!
//! What each drawn row measured is kept by its place, and moves with the
//! keyed rows as others arrive above. A row not drawn yet counts as the
//! estimate, so the row being read would jump as one above it turns out
//! taller: once laid out, and before anything is placed, the list scrolls by
//! as much as that row is off, and the frame shows it where it was.

use {
    super::{super::Painter, scroll::Pad},
    crate::app::MoonframeApp,
    gpui_kit::*,
    moonframe_core::{List, ListAnchor, ListScroll, ListWindow, OwnHeights, RowHeights, Workspace},
    std::{
        cell::RefCell,
        collections::{HashMap, HashSet},
        ops::Range,
        rc::Rc,
        time::{Duration, Instant},
    },
};

/// How long a list not drawn is remembered.
const FORGET: Duration = Duration::from_secs(60);
/// Less than this is layout's rounding, not a move.
const SLACK: f32 = 0.5;
/// Rows are built this far past each edge of the box, in heights of it, and
/// again once those left are nearer than that.
const AHEAD: f32 = 0.75;
const NEAR: f32 = 0.25;
/// Rows built while text is selected, at most: those it runs over stay.
const MOST_SELECTED: usize = 200;

thread_local! {
    /// What each list's rows measured, by window and place.
    static SIZED: RefCell<HashMap<String, Sized>> = RefCell::default();
    /// The windows with text selected.
    static SELECTING: RefCell<HashSet<WindowId>> = RefCell::default();
}

/// Notes whether `window` has text selected: its lists then keep the rows
/// built, as only what is drawn is copied.
pub(crate) fn selecting(window: WindowId, selecting: bool) {
    SELECTING.with_borrow_mut(|windows| {
        if selecting {
            windows.insert(window);
        } else {
            windows.remove(&window);
        }
    });
}

/// The rows of one list as they measured.
struct Sized {
    /// The list's `id`: another list in its place starts afresh.
    id: String,
    /// How wide the rows were, at what zoom: they wrap elsewhere at another.
    width: f32,
    /// Each row's height, and whether it measured that as it is now.
    rows: Vec<(f32, bool)>,
    /// The same, added up; `None` once a row changed.
    known: Option<std::sync::Arc<OwnHeights>>,
    /// The rows built last, with what tells them apart.
    start: usize,
    keys: Vec<Option<ListAnchor>>,
    /// The rows at its very start with nothing to tell them apart, such as
    /// a button: others arrive and go under them.
    lead: usize,
    seen: Instant,
}

fn key(window: Option<WindowId>, path: &str) -> String {
    format!("{window:?}/{path}")
}

fn keys(list: &List) -> Vec<Option<ListAnchor>> {
    (list.start..list.start + list.rows.len())
        .map(|index| list.row_anchor(index))
        .collect()
}

impl Sized {
    fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            width: 0.0,
            rows: Vec::new(),
            known: None,
            start: 0,
            keys: Vec::new(),
            lead: 0,
            seen: Instant::now(),
        }
    }

    /// Notes the rows built, from `start`.
    fn built(&mut self, start: usize, keys: Vec<Option<ListAnchor>>) {
        if start == 0 {
            self.lead = keys.iter().take_while(|key| key.is_none()).count();
        }
        self.start = start;
        self.keys = keys;
    }

    /// Follows the rows to their places in `list` as it is now: by a row
    /// built then and now, else, as rows arrive above, by how many more
    /// there are.
    fn follow(&mut self, list: &List, estimate: f32) {
        let now = keys(list);
        if self.rows.len() == list.count && self.start == list.start && self.keys == now {
            return;
        }
        let places: HashMap<String, usize> = now
            .iter()
            .enumerate()
            .filter_map(|(offset, key)| Some((format!("{:?}", key.as_ref()?), list.start + offset)))
            .collect();
        let old: Vec<(usize, Option<usize>)> = self
            .keys
            .iter()
            .enumerate()
            .filter_map(|(offset, key)| {
                let key = format!("{:?}", key.as_ref()?);
                Some((self.start + offset, places.get(&key).copied()))
            })
            .collect();
        let measured: Vec<(usize, (f32, bool))> = old
            .iter()
            .filter_map(|(was, is)| Some(((*is)?, *self.rows.get(*was)?)))
            .collect();
        let moved = old
            .iter()
            .find_map(|(was, is)| Some((*was, (*is)?)))
            .or_else(|| {
                // None of them is built now: they went down by as many rows
                // as there are more, or, where rows go at the start, up.
                let (was, _) = old.first()?;
                match list.count.checked_sub(self.rows.len()) {
                    Some(more) => Some((*was, was + more)),
                    None if list.frame.follow => {
                        Some((*was, was.checked_sub(self.rows.len() - list.count)?))
                    },
                    None => None,
                }
            });
        let lead = self.lead.min(self.rows.len());
        match moved {
            Some((was, is)) if is > was => {
                let more = std::iter::repeat_n((estimate, false), is - was);
                self.rows.splice(lead..lead, more);
            },
            Some((was, is)) => {
                self.rows
                    .drain(lead..(lead + was - is).min(self.rows.len()));
            },
            None => {},
        }
        self.rows.resize(list.count, (estimate, false));
        // One that arrived among them moved only those under it.
        for (index, row) in measured {
            if let Some(slot) = self.rows.get_mut(index) {
                *slot = row;
            }
        }
        self.built(list.start, now);
        self.known = None;
    }

    fn known(&mut self) -> std::sync::Arc<OwnHeights> {
        self.known
            .get_or_insert_with(|| OwnHeights::new(self.rows.iter().map(|(height, _)| *height)))
            .clone()
    }
}

/// Gives the list `id` of `owner`, drawn at `path`, what its rows measured,
/// before it is drawn again.
pub(super) fn fill(
    workspace: &mut Workspace,
    owner: &str,
    id: &str,
    window: Option<WindowId>,
    path: &str,
) {
    let Some(list) = workspace.list(owner, id) else {
        return;
    };
    let RowHeights::Measured { estimate, .. } = list.row_height else {
        return;
    };
    let known = SIZED.with_borrow_mut(|lists| {
        let sized = lists.get_mut(&key(window, path)).filter(|s| s.id == id)?;
        sized.follow(list, estimate);
        Some(sized.known())
    });
    if known.is_some() {
        workspace.set_row_heights(owner, id, RowHeights::Measured { estimate, known });
    }
}

/// The rows `ahead`, no more than a list builds: `shown` ones first, and as
/// many on each side of them.
fn capped(ahead: Range<usize>, shown: &Range<usize>) -> Range<usize> {
    if ahead.len() <= ListWindow::MAX {
        return ahead;
    }
    let spare = ListWindow::MAX.saturating_sub(shown.len()) / 2;
    let start = shown.start.saturating_sub(spare).max(ahead.start);
    start..(start + ListWindow::MAX).min(ahead.end)
}

/// The rows to build for `list`, scrolled `scrolled` down in a box `height`
/// tall, if those built are too few, or many more than it needs.
pub(super) fn wanted(
    list: &List,
    window: Option<WindowId>,
    scrolled: f32,
    height: f32,
) -> Option<ListWindow> {
    let around = |past: f32| -> Range<usize> {
        let top = (scrolled - height * past).max(0.0);
        let bottom = scrolled + height * (1.0 + past);
        list.row_height.shown(top, bottom - top, list.count)
    };
    let built = list.start..list.start + list.rows.len();
    let ahead = capped(around(AHEAD), &around(0.0));
    let near = around(NEAR);
    let near = near.start.max(ahead.start)..near.end.min(ahead.end);
    let holds = near.start >= built.start && near.end <= built.end;
    let selecting =
        window.is_some_and(|window| SELECTING.with_borrow(|selecting| selecting.contains(&window)));
    if holds && (selecting || built.len() <= ahead.len() * 2 + super::OVERSCAN) {
        return None;
    }
    let union = built.start.min(ahead.start)..built.end.max(ahead.end);
    let rows = if selecting && union.len() <= MOST_SELECTED {
        union
    } else {
        ahead
    };
    (rows != built).then(|| ListWindow {
        start: rows.start,
        len: rows.len(),
    })
}

/// Whether some of the rows `shown` have not measured as they are now, so
/// that where the list ends is only an estimate.
pub(super) fn unsure(window: Option<WindowId>, path: &str, shown: &Range<usize>) -> bool {
    SIZED.with_borrow(|lists| {
        let rows = lists.get(&key(window, path)).map(|sized| &sized.rows);
        rows.and_then(|rows| rows.get(shown.clone()))
            .is_none_or(|rows| rows.iter().any(|row| !row.1))
    })
}

/// The rows of a list drawn this frame, and how it is scrolled.
pub(super) struct Rows {
    pub(super) list: Drawn,
    pub(super) handle: ScrollHandle,
    pub(super) scrolled: f32,
    /// How far down it was before a `scroll_to` moved it.
    pub(super) from: f32,
    /// It goes to its end this frame, which moves it by itself.
    pub(super) to_end: bool,
    /// The row a `scroll_to` asked for this frame.
    pub(super) to_row: Option<usize>,
}

/// What is kept of a list until its rows are laid out.
pub(super) struct Drawn {
    window: Option<WindowId>,
    path: String,
    pad: Pad,
    id: String,
    count: usize,
    heights: RowHeights,
    estimate: f32,
    /// The rows built: from `start`, each with what tells it apart.
    start: usize,
    anchors: Vec<Option<ListAnchor>>,
    /// It grows at its end: what arrives at its top is older.
    follow: bool,
    /// Its mod is told which rows show.
    tells: bool,
    app: WeakEntity<MoonframeApp>,
}

impl Drawn {
    pub(super) fn new(
        list: &List,
        painter: &Painter<'_, '_>,
        path: &str,
        pad: Pad,
        app: WeakEntity<MoonframeApp>,
    ) -> Self {
        Self {
            window: painter.window,
            path: path.to_owned(),
            pad,
            id: list.id.clone(),
            count: list.count,
            heights: list.row_height.clone(),
            estimate: match list.row_height {
                RowHeights::Measured { estimate, .. } => estimate,
                _ => 0.0,
            },
            start: list.start,
            anchors: keys(list),
            follow: list.frame.follow,
            tells: list.range.is_some(),
            app,
        }
    }
}

type Laid = Rc<RefCell<Vec<LayoutId>>>;

/// The rows `children` (those built) with the room of the others around
/// them, and where they note their layout for [`wrap`].
pub(super) fn body(list: &List, gap: f32, children: Vec<AnyElement>) -> (Div, Laid) {
    let laid = Laid::default();
    let heights = &list.row_height;
    let end = list.start + children.len();
    let room = |height: f32| div().flex_shrink_0().h(crate::zoom::px(height));
    let note = |element: Div| Noter {
        inner: element.into_any_element(),
        laid: laid.clone(),
    };
    let rows: Vec<Noter> = children
        .into_iter()
        .enumerate()
        .map(|(offset, child)| {
            let last = list.start + offset + 1 == list.count;
            let gap = if last {
                0.0
            } else {
                gap
            };
            note(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .w_full()
                    .pb(crate::zoom::px(gap))
                    .child(child),
            )
        })
        .collect();
    let body = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w_full()
        .child(note(room(heights.top(list.start))))
        .children(rows)
        .child(room(heights.total(list.count) - heights.top(end)));
    (body, laid)
}

/// `element`, the list drawn, which keeps the row being read in place and
/// notes what its rows measured.
pub(super) fn wrap(element: AnyElement, rows: Rows, laid: Laid) -> AnyElement {
    Keeper {
        inner: element,
        rows,
        laid,
    }
    .into_any_element()
}

struct Keeper {
    inner: AnyElement,
    rows: Rows,
    laid: Laid,
}

/// Each row built as it is laid out: its top among the list's rows, and its
/// height.
type Placed = Vec<(f32, f32)>;

/// Which of the rows built from `start` stays in place: the first showing
/// that was `measured` before, as one that was not may have shown at the
/// wrong place; else the first showing.
fn reading(
    heights: &RowHeights,
    start: usize,
    count: usize,
    (scrolled, height): (f32, f32),
    measured: impl Fn(usize) -> bool,
) -> Option<usize> {
    let mut showing = (start..start + count).filter(|index| {
        let top = heights.top(*index);
        top + heights.height(*index) > scrolled + SLACK && top < scrolled + height
    });
    let first = showing.next()?;
    std::iter::once(first)
        .chain(showing)
        .find(|index| measured(*index))
        .or(Some(first))
}

impl Keeper {
    /// How far down the list is to scroll, now that its rows are `placed`.
    fn scrolled(&self, placed: &Placed, sized: Option<&Sized>) -> f32 {
        let Rows {
            list,
            scrolled,
            from,
            ..
        } = &self.rows;
        let (heights, start) = (&list.heights, list.start);
        let height = crate::zoom::unscaled(self.rows.handle.bounds().size.height);
        let below = |index: usize| placed.get(index.checked_sub(start)?).copied();
        if let Some(row) = self.rows.to_row.and_then(below) {
            let one = RowHeights::each([row.0, row.1]);
            return ListScroll::Row(2).offset(*from, height, list.pad.top, &one, 2);
        }
        // At the top, what arrives joins it.
        if *scrolled <= SLACK && !list.follow {
            return *scrolled;
        }
        let show = (scrolled - list.pad.top, height);
        let row = reading(heights, start, placed.len(), show, |index| {
            sized.is_some_and(|sized| sized.rows.get(index).is_some_and(|row| row.1))
        });
        let Some((index, (top, _))) = row.and_then(|index| Some((index, below(index)?))) else {
            return *scrolled;
        };
        scrolled + top - heights.top(index)
    }
}

impl Element for Keeper {
    type PrepaintState = ();
    type RequestLayoutState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let laid: Vec<Bounds<Pixels>> = self
            .laid
            .borrow()
            .iter()
            .map(|id| window.layout_bounds(*id))
            .collect();
        let Some((above, laid)) = laid.split_first() else {
            self.inner.prepaint(window, cx);
            return;
        };
        let placed: Placed = laid
            .iter()
            .map(|row| {
                let top = crate::zoom::unscaled(row.top() - above.top());
                (top, crate::zoom::unscaled(row.size.height))
            })
            .collect();
        let width = f32::from(above.size.width) / crate::zoom::scale();
        let drawn = &self.rows.list;
        let kept_at = key(drawn.window, &drawn.path);
        let was = SIZED.with_borrow_mut(|lists| {
            let now = Instant::now();
            lists.retain(|_, sized| now.saturating_duration_since(sized.seen) < FORGET);
            lists.remove(&kept_at).filter(|sized| sized.id == drawn.id)
        });
        // At another width, what a row measured is only an estimate.
        let was = was.map(|mut sized| {
            if (sized.width - width).abs() > SLACK {
                sized.rows.iter_mut().for_each(|row| row.1 = false);
            }
            sized
        });
        let mut moved = false;
        if !self.rows.to_end {
            let to = self.scrolled(&placed, was.as_ref()).max(0.0);
            if (to - self.rows.scrolled).abs() > SLACK {
                moved = true;
                let handle = &self.rows.handle;
                handle.set_offset(point(handle.offset().x, crate::zoom::px(-to)));
            }
        }
        self.inner.prepaint(window, cx);

        let drawn = &mut self.rows.list;
        let mut sized = was.unwrap_or_else(|| Sized::new(&drawn.id));
        let built = drawn.start..drawn.start + drawn.anchors.len();
        sized.width = width;
        sized.seen = Instant::now();
        sized.built(drawn.start, std::mem::take(&mut drawn.anchors));
        sized.rows.resize(drawn.count, (drawn.estimate, false));
        let mut changed = false;
        for (row, (_, height)) in sized.rows.iter_mut().skip(drawn.start).zip(&placed) {
            if (row.0 - height).abs() > SLACK / 8.0 {
                changed = true;
                row.0 = *height;
            }
            row.1 = true;
        }
        if changed {
            sized.known = None;
        }
        let heights = RowHeights::Each(sized.known());
        SIZED.with_borrow_mut(|lists| lists.insert(kept_at, sized));
        if changed || moved {
            super::scroll::measured(drawn.window, &drawn.path, &heights);
        }
        // Rows shorter than they were taken to be leave room for more, and
        // the mod is told of rows where they are.
        let handle = &self.rows.handle;
        let scrolled = crate::zoom::unscaled(-handle.offset().y) - drawn.pad.top;
        let height = crate::zoom::unscaled(handle.bounds().size.height);
        let shown = heights.shown(scrolled.max(0.0), height, drawn.count);
        // More show than a list builds: another frame has no more of them.
        let missing = height > 0.0
            && shown.len() < ListWindow::MAX
            && (shown.start < built.start || shown.end > built.end);
        if missing || ((changed || moved) && drawn.tells) {
            let app = drawn.app.clone();
            window.on_next_frame(move |_, cx| {
                let _ = app.update(cx, |_, cx| cx.notify());
            });
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

/// A box that notes its layout.
struct Noter {
    inner: AnyElement,
    laid: Laid,
}

impl Element for Noter {
    type PrepaintState = ();
    type RequestLayoutState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let id = self.inner.request_layout(window, cx);
        self.laid.borrow_mut().push(id);
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
