#![doc = include_str!("../README.md")]

mod geometry;

pub use geometry::{Point, Rect};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScreenId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u64);

/// Full translated screen and its visible portion, both in output-global coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenView {
    pub id: ScreenId,
    pub rect: Rect,
    pub clip: Rect,
}

/// A mapped window. Clip against the screen before painting in stacking order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowView {
    pub id: WindowId,
    pub screen: ScreenId,
    /// Original screen-local placement.
    pub local: Rect,
    /// Full global placement. An unrepresentable off-output origin saturates.
    pub rect: Rect,
    /// Global scissor rectangle, without subtracting overlapping windows.
    pub clip: Rect,
}

/// The topmost target. Both window fields are absent over the screen background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub screen: ScreenId,
    pub window: Option<WindowId>,
    pub screen_local: Point,
    pub window_local: Option<Point>,
}

#[derive(Clone, Debug)]
struct Window {
    id: WindowId,
    local: Rect,
}

#[derive(Clone, Debug)]
struct Screen {
    id: ScreenId,
    // Bottom to top, including offscreen windows.
    windows: Vec<Window>,
}

#[derive(Clone, Debug)]
struct Drag {
    start_y: i32,
    offset: i32,
}

/// Owns only geometry, stacking order and input state. The first screen is frontmost.
#[derive(Clone, Debug)]
pub struct Layout {
    output: Rect,
    screens: VecDeque<Screen>,
    focused: Option<WindowId>,
    drag: Option<Drag>,
}

impl Layout {
    /// An empty output suspends painting and input until resized.
    pub fn new(output: Rect) -> Self {
        Self {
            output,
            screens: VecDeque::new(),
            focused: None,
            drag: None,
        }
    }

    pub fn output(&self) -> Rect {
        self.output
    }

    /// Preserve local placements. A changed output invalidates the pointer anchor.
    pub fn resize_output(&mut self, output: Rect) -> bool {
        if self.output == output {
            return false;
        }
        self.output = output;
        self.cancel_drag();
        true
    }

    pub fn front(&self) -> Option<ScreenId> {
        self.screens.front().map(|s| s.id)
    }

    pub fn screen_count(&self) -> usize {
        self.screens.len()
    }

    pub fn focused(&self) -> Option<WindowId> {
        self.focused
    }

    /// Append behind existing screens.
    pub fn add_screen(&mut self, id: ScreenId) -> bool {
        if self.screens.iter().any(|s| s.id == id) {
            return false;
        }
        self.screens.push_back(Screen {
            id,
            windows: Vec::new(),
        });
        true
    }

    /// Removing either participant ends the drag. No replacement gets automatic focus.
    pub fn remove_screen(&mut self, id: ScreenId) -> bool {
        let Some(index) = self.screens.iter().position(|s| s.id == id) else {
            return false;
        };
        if let Some(screen) = self.screens.remove(index)
            && screen.windows.iter().any(|w| Some(w.id) == self.focused)
        {
            self.clear_focus();
        }
        if index < 2 {
            self.cancel_drag();
        }
        true
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn offset_y(&self) -> i32 {
        self.drag.as_ref().map_or(0, |drag| drag.offset)
    }

    /// Capture a global pointer Y or a keyboard anchor (typically zero).
    pub fn begin_drag(&mut self, pointer_y: i32) -> bool {
        if self.dragging() || self.screens.len() < 2 || self.output.is_empty() {
            return false;
        }
        self.drag = Some(Drag {
            start_y: pointer_y,
            offset: 0,
        });
        true
    }

    /// Absolute input, so crossing either clamp never shifts the anchor.
    pub fn drag_to(&mut self, pointer_y: i32) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        let offset = pointer_y
            .saturating_sub(drag.start_y)
            .clamp(0, self.output.height);
        std::mem::replace(&mut drag.offset, offset) != offset
    }

    /// At half height or more, promote the revealed screen.
    pub fn release_drag(&mut self) -> bool {
        if self.dragging() && self.offset_y() >= self.output.height - self.offset_y() {
            self.rotate_next()
        } else {
            self.cancel_drag()
        }
    }

    pub fn cancel_drag(&mut self) -> bool {
        if self.drag.take().is_none() {
            return false;
        }
        self.retain_front_focus();
        true
    }

    pub fn rotate_next(&mut self) -> bool {
        if self.screens.len() < 2 {
            return false;
        }
        self.screens.rotate_left(1);
        self.finish_rotation();
        true
    }

    pub fn rotate_previous(&mut self) -> bool {
        if self.screens.len() < 2 {
            return false;
        }
        self.screens.rotate_right(1);
        self.finish_rotation();
        true
    }

    fn finish_rotation(&mut self) {
        self.drag = None;
        self.retain_front_focus();
    }

    fn retain_front_focus(&mut self) {
        if let Some(id) = self.focused
            && !self
                .screens
                .front()
                .is_some_and(|s| s.windows.iter().any(|w| w.id == id))
        {
            self.clear_focus();
        }
    }

    fn locate(&self, id: WindowId) -> Option<(usize, usize)> {
        self.screens.iter().enumerate().find_map(|(i, screen)| {
            screen
                .windows
                .iter()
                .position(|w| w.id == id)
                .map(|j| (i, j))
        })
    }

    pub fn window_rect(&self, id: WindowId) -> Option<Rect> {
        let (i, j) = self.locate(id)?;
        Some(self.screens[i].windows[j].local)
    }

    /// Insert on top without assigning keyboard focus.
    pub fn add_window(&mut self, screen: ScreenId, id: WindowId, local: Rect) -> bool {
        if local.is_empty() || self.locate(id).is_some() {
            return false;
        }
        let Some(owner) = self.screens.iter_mut().find(|s| s.id == screen) else {
            return false;
        };
        owner.windows.push(Window { id, local });
        true
    }

    pub fn remove_window(&mut self, id: WindowId) -> bool {
        let Some((i, j)) = self.locate(id) else {
            return false;
        };
        self.screens[i].windows.remove(j);
        if self.focused == Some(id) {
            self.clear_focus();
        }
        true
    }

    pub fn move_window(&mut self, id: WindowId, origin: Point) -> bool {
        let Some((i, j)) = self.locate(id) else {
            return false;
        };
        let local = &mut self.screens[i].windows[j].local;
        let changed = (local.x, local.y) != (origin.x, origin.y);
        local.x = origin.x;
        local.y = origin.y;
        changed
    }

    pub fn set_window_rect(&mut self, id: WindowId, local: Rect) -> bool {
        let Some((i, j)) = self.locate(id) else {
            return false;
        };
        !local.is_empty()
            && std::mem::replace(&mut self.screens[i].windows[j].local, local) != local
    }

    /// Change stacking without changing keyboard focus.
    pub fn raise(&mut self, id: WindowId) -> bool {
        let Some((i, j)) = self.locate(id) else {
            return false;
        };
        let suffix = &mut self.screens[i].windows[j..];
        suffix.rotate_left(1);
        suffix.len() > 1
    }

    /// Explicit focus is allowed only for mapped windows intersecting a visible screen.
    pub fn focus(&mut self, id: WindowId) -> bool {
        if !self
            .visible_screens()
            .any(|s| self.visible_windows(s.id).any(|w| w.id == id))
        {
            return false;
        }
        let raised = self.raise(id);
        self.focused.replace(id) != Some(id) || raised
    }

    pub fn clear_focus(&mut self) -> bool {
        self.focused.take().is_some()
    }

    fn view(&self, index: usize) -> Option<ScreenView> {
        let id = self.screens.get(index)?.id;
        let offset = self.offset_y();
        let mut rect = self.output;
        let mut clip = rect;
        match index {
            0 => {
                rect.y = rect.y.checked_add(offset)?;
                clip.y = rect.y;
                clip.height -= offset;
            },
            1 => clip.height = offset,
            _ => return None,
        }
        (!clip.is_empty()).then_some(ScreenView { id, rect, clip })
    }

    /// Paint the exposed slice first, then the translated front.
    pub fn visible_screens(&self) -> impl DoubleEndedIterator<Item = ScreenView> + '_ {
        [1, 0].into_iter().filter_map(|i| self.view(i))
    }

    pub fn visible_windows(
        &self,
        screen: ScreenId,
    ) -> impl DoubleEndedIterator<Item = WindowView> + '_ {
        self.screens
            .iter()
            .take(2)
            .enumerate()
            .filter_map(move |(i, s)| {
                if s.id != screen {
                    return None;
                }
                Some((self.view(i)?, s))
            })
            .flat_map(|(view, s)| {
                // Both visible slices start at their respective screen origins.
                let bounds = Rect::new(0, 0, view.clip.width, view.clip.height);
                s.windows.iter().filter_map(move |w| {
                    let clip = w.local.intersection(bounds)?;
                    Some(WindowView {
                        screen: s.id,
                        id: w.id,
                        local: w.local,
                        rect: w.local.translated(view.rect),
                        clip: clip.translated(view.rect),
                    })
                })
            })
    }

    /// Resolve the screen before searching windows. Background never falls through.
    pub fn hit_test(&self, point: Point) -> Option<Hit> {
        if !self.output.contains(point) {
            return None;
        }
        // Once inside a screen's slice, only the local window bounds matter.
        // Avoid building global placements for every miss in a pointer trace.
        let mut screen_local = point.relative_to(self.output);
        let offset = self.offset_y();
        let index = if screen_local.y < offset {
            1
        } else {
            screen_local.y -= offset;
            0
        };
        let screen = self.screens.get(index)?;
        let window = screen
            .windows
            .iter()
            .rev()
            .find(|w| w.local.contains(screen_local));
        Some(Hit {
            screen: screen.id,
            window: window.map(|w| w.id),
            screen_local,
            window_local: window.map(|w| screen_local.relative_to(w.local)),
        })
    }
}
