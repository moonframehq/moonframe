//! Screens, frames and tabs. No Wayland here: everything is plain geometry.

use {
    meridian_layout::{Layout, Point, Rect, ScreenId, WindowId},
    meridian_look::Frame,
};

/// One frame on screen. Its members are windows, shown one at a time as tabs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stack {
    pub id: WindowId,
    pub screen: ScreenId,
    pub members: Vec<u64>,
    pub active: usize,
    pub restore: Option<Rect>,
}

impl Stack {
    pub fn window(&self) -> u64 {
        self.members[self.active]
    }
}

// How much of a frame stays on screen, so its tab can always be reached.
const KEEP: i32 = 64;
// A screen let go this close to an edge finishes the trip on its own.
const SNAP: i32 = 40;
pub const SMALLEST: (i32, i32) = (160, 80);

pub struct Model {
    layout: Layout,
    stacks: Vec<Stack>,
    next: u64,
    pub insets: Frame,
    pub bar: i32,
    /// Room the panel takes on the right, which zoomed windows leave free.
    pub side: i32,
}

impl Model {
    pub fn new(screens: usize, insets: Frame, bar: i32) -> Self {
        let mut layout = Layout::new(Rect::new(0, 0, 0, 0));
        for i in 0..screens {
            layout.add_screen(ScreenId(i as u64));
        }
        Self {
            layout,
            stacks: Vec::new(),
            next: 0,
            insets,
            bar,
            side: 0,
        }
    }

    pub fn output(&self) -> Rect {
        self.layout.output()
    }

    pub fn resize_output(&mut self, output: Rect) {
        self.layout.resize_output(output);
    }

    pub fn front(&self) -> ScreenId {
        self.layout.front().unwrap_or(ScreenId(0))
    }

    pub fn offset(&self) -> i32 {
        self.layout.offset_y()
    }

    /// Visible screens and how far down each starts, back to front.
    pub fn screens(&self) -> Vec<(ScreenId, i32)> {
        let views = self.layout.visible_screens();
        views.map(|s| (s.id, s.rect.y)).collect()
    }

    /// Visible frames on a screen in output coordinates, bottom to top.
    pub fn frames(&self, screen: ScreenId) -> Vec<(&Stack, Rect)> {
        let views = self.layout.visible_windows(screen);
        views
            .filter_map(|v| Some((self.stack(v.id)?, v.rect)))
            .collect()
    }

    pub fn stack(&self, id: WindowId) -> Option<&Stack> {
        self.stacks.iter().find(|s| s.id == id)
    }

    pub fn stack_of(&self, window: u64) -> Option<&Stack> {
        self.stacks.iter().find(|s| s.members.contains(&window))
    }

    fn stack_mut(&mut self, id: WindowId) -> Option<&mut Stack> {
        self.stacks.iter_mut().find(|s| s.id == id)
    }

    pub fn rect(&self, id: WindowId) -> Option<Rect> {
        self.layout.window_rect(id)
    }

    pub fn focused(&self) -> Option<&Stack> {
        self.stack(self.layout.focused()?)
    }

    pub fn focused_window(&self) -> Option<u64> {
        self.focused().map(Stack::window)
    }

    pub fn outer(&self, content: (i32, i32)) -> (i32, i32) {
        (
            content.0 + self.insets.left + self.insets.right,
            content.1 + self.insets.top + self.insets.bottom,
        )
    }

    pub fn content(&self, outer: Rect) -> (i32, i32) {
        (
            (outer.width - self.insets.left - self.insets.right).max(1),
            (outer.height - self.insets.top - self.insets.bottom).max(1),
        )
    }

    fn clamp(&self, at: Point, width: i32) -> Point {
        let out = self.output();
        Point::new(
            at.x.clamp(KEEP - width, (out.width - KEEP).max(KEEP - width)),
            at.y.clamp(self.bar, (out.height - self.insets.top).max(self.bar)),
        )
    }

    /// Open a window in a frame of its own. Without a place, new ones cascade.
    pub fn open(&mut self, window: u64, screen: ScreenId, content: (i32, i32), at: Option<Point>) {
        let (width, height) = self.outer(content);
        let count = self.stacks.iter().filter(|s| s.screen == screen).count() as i32;
        let step = count % 7 * 34;
        let at = at.unwrap_or(Point::new(150 + step, self.bar + 26 + step));
        let at = self.clamp(at, width);
        self.next += 1;
        let id = WindowId(self.next);
        if !self
            .layout
            .add_window(screen, id, Rect::new(at.x, at.y, width, height))
        {
            return;
        }
        self.stacks.push(Stack {
            id,
            screen,
            members: vec![window],
            active: 0,
            restore: None,
        });
    }

    pub fn close(&mut self, window: u64) {
        let Some(i) = self.stacks.iter().position(|s| s.members.contains(&window)) else {
            return;
        };
        let stack = &mut self.stacks[i];
        if let Some(j) = stack.members.iter().position(|w| *w == window) {
            stack.members.remove(j);
            // Closing a tab shows its neighbor, not the first one.
            if stack.active > j || stack.active == stack.members.len() {
                stack.active = stack.active.saturating_sub(1);
            }
        }
        if stack.members.is_empty() {
            let id = self.stacks.remove(i).id;
            self.layout.remove_window(id);
            self.focus_top();
        }
    }

    /// Give the keyboard to the top frame of the front screen, if any.
    pub fn focus_top(&mut self) {
        let front = self.front();
        let top = self.layout.visible_windows(front).next_back().map(|v| v.id);
        match top {
            Some(id) => self.layout.focus(id),
            None => self.layout.clear_focus(),
        };
    }

    /// Show a window: its tab, on top, on a visible screen, with the keyboard.
    pub fn select(&mut self, window: u64) {
        let Some(stack) = self.stacks.iter_mut().find(|s| s.members.contains(&window)) else {
            return;
        };
        if let Some(i) = stack.members.iter().position(|w| *w == window) {
            stack.active = i;
        }
        let (id, screen) = (stack.id, stack.screen);
        if !self.layout.focus(id) && self.layout.focused() != Some(id) {
            self.show(screen);
            self.layout.focus(id);
        }
    }

    pub fn show(&mut self, screen: ScreenId) {
        // Rotation visits every screen, so this ends even for an unknown one.
        for _ in 0..self.layout.screen_count() {
            if self.front() == screen {
                break;
            }
            self.layout.rotate_next();
        }
        self.focus_top();
    }

    /// The depth gadget: the front screen goes behind the others.
    pub fn send_back(&mut self) {
        self.layout.rotate_next();
        self.focus_top();
    }

    pub fn move_to(&mut self, id: WindowId, at: Point) {
        if let Some(rect) = self.rect(id) {
            let at = self.clamp(at, rect.width);
            if self.layout.move_window(id, at)
                && let Some(stack) = self.stack_mut(id)
            {
                stack.restore = None;
            }
        }
    }

    /// Resize to a content size, keeping the top left corner.
    pub fn resize(&mut self, id: WindowId, content: (i32, i32)) {
        if let Some(mut rect) = self.rect(id) {
            (rect.width, rect.height) = self.outer(content);
            self.layout.set_window_rect(id, rect);
        }
    }

    /// Fill the screen below its bar, or go back to the earlier place.
    pub fn zoom(&mut self, id: WindowId) {
        let out = self.output();
        let full = Rect::new(0, self.bar, out.width - self.side, out.height - self.bar);
        let Some(rect) = self.rect(id) else {
            return;
        };
        let Some(stack) = self.stack_mut(id) else {
            return;
        };
        let to = stack.restore.take().unwrap_or_else(|| {
            stack.restore = Some(rect);
            full
        });
        self.layout.set_window_rect(id, to);
    }

    /// Take one tab out into a frame of its own, at the pointer.
    pub fn tear(&mut self, window: u64, at: Point) -> Option<WindowId> {
        let stack = self.stack_of(window)?;
        if stack.members.len() < 2 {
            return Some(stack.id);
        }
        let screen = stack.screen;
        let content = self.content(self.rect(stack.id)?);
        self.close(window);
        self.open(window, screen, content, Some(at));
        self.select(window);
        Some(self.stack_of(window)?.id)
    }

    /// The frame whose tab row is under a point, ignoring the one being moved.
    pub fn tabs_at(&self, point: Point, moving: WindowId) -> Option<WindowId> {
        let screen = self
            .layout
            .visible_screens()
            .rev()
            .find(|s| s.clip.contains(point))?;
        for view in self.layout.visible_windows(screen.id).rev() {
            if view.id == moving || !view.clip.contains(point) {
                continue;
            }
            return (point.y < view.rect.y + self.insets.top).then_some(view.id);
        }
        None
    }

    /// Drop one frame's tabs into another. The moved tab stays in front.
    pub fn join(&mut self, from: WindowId, onto: WindowId) {
        if from == onto || self.stack(onto).is_none() {
            return;
        }
        let Some(i) = self.stacks.iter().position(|s| s.id == from) else {
            return;
        };
        let moved = self.stacks.remove(i);
        self.layout.remove_window(from);
        if let Some(stack) = self.stack_mut(onto) {
            stack.active = stack.members.len() + moved.active;
            stack.members.extend(&moved.members);
        }
        self.select(moved.members[moved.active]);
    }

    /// Every window on the front screen in a steady order, for Alt+Tab.
    pub fn cycle(&mut self, back: bool) {
        let front = self.front();
        let mut windows: Vec<u64> = self
            .stacks
            .iter()
            .filter(|s| s.screen == front)
            .flat_map(|s| s.members.iter().copied())
            .collect();
        windows.sort_unstable();
        if windows.is_empty() {
            return;
        }
        let now = self.focused_window();
        let at = windows.iter().position(|w| Some(*w) == now);
        let count = windows.len();
        let next = match (at, back) {
            (Some(i), false) => (i + 1) % count,
            (Some(i), true) => (i + count - 1) % count,
            (None, _) => 0,
        };
        self.select(windows[next]);
    }

    /// Slide the front screen. It stays wherever it is let go.
    pub fn pull(&mut self, offset: i32) {
        if !self.layout.dragging() && !self.layout.begin_drag(0) {
            return;
        }
        self.layout.drag_to(offset);
    }

    pub fn let_go(&mut self) {
        let offset = self.offset();
        if offset < SNAP {
            self.layout.cancel_drag();
        } else if offset > self.output().height - SNAP {
            self.send_back();
        }
        let focus = self.layout.focused();
        let visible = self
            .screens()
            .iter()
            .any(|(s, _)| self.frames(*s).iter().any(|(f, _)| Some(f.id) == focus));
        if !visible {
            self.focus_top();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: ScreenId = ScreenId(0);
    const RIGHT: ScreenId = ScreenId(1);

    fn model() -> Model {
        let insets = Frame {
            left: 2,
            top: 29,
            right: 2,
            bottom: 2,
            shadow: 24,
        };
        let mut m = Model::new(2, insets, 32);
        m.resize_output(Rect::new(0, 0, 1280, 720));
        for window in 1..=3 {
            m.open(window, LEFT, (300, 200), None);
            m.select(window);
        }
        m
    }

    fn id(m: &Model, window: u64) -> WindowId {
        m.stack_of(window).map_or(WindowId(0), |s| s.id)
    }

    #[test]
    fn new_windows_cascade_below_the_bar_and_take_focus() {
        let m = model();
        assert_eq!(m.focused_window(), Some(3));
        let frames = m.frames(LEFT);
        for pair in frames.windows(2) {
            assert!(pair[1].1.x > pair[0].1.x && pair[1].1.y > pair[0].1.y);
        }
        assert!(frames.iter().all(|(_, r)| r.y >= 32 && r.width == 304));
    }

    #[test]
    fn joining_and_tearing_keep_every_window() {
        let mut m = model();
        let (one, two) = (id(&m, 1), id(&m, 2));
        m.join(two, one);
        assert_eq!(m.stack(one).map(|s| s.members.clone()), Some(vec![1, 2]));
        assert_eq!(m.focused_window(), Some(2));
        assert!(m.stack(two).is_none());
        // The selected tab closes: its neighbor shows, the frame stays.
        m.close(2);
        assert_eq!(m.stack(one).map(Stack::window), Some(1));
        let three = id(&m, 3);
        m.join(three, one);
        let torn = m.tear(1, Point::new(500, 300));
        assert_eq!(torn, Some(id(&m, 1)));
        assert_ne!(id(&m, 1), id(&m, 3));
        assert_eq!(m.focused_window(), Some(1));
        // A frame's only tab moves with it.
        assert_eq!(m.tear(1, Point::new(0, 0)), torn);
    }

    #[test]
    fn a_tab_can_always_be_reached() {
        let mut m = model();
        let one = id(&m, 1);
        for at in [(-9_000, -9_000), (9_000, 9_000)] {
            m.move_to(one, Point::new(at.0, at.1));
            let r = m.rect(one).unwrap_or(Rect::new(0, 0, 0, 0));
            assert!(r.x + r.width >= KEEP && r.x <= 1280 - KEEP);
            assert!(r.y >= 32 && r.y + 29 <= 720);
        }
    }

    #[test]
    fn zoom_returns_to_the_same_place() {
        let mut m = model();
        let one = id(&m, 1);
        let before = m.rect(one);
        m.zoom(one);
        assert_eq!(m.rect(one), Some(Rect::new(0, 32, 1280, 688)));
        m.zoom(one);
        assert_eq!(m.rect(one), before);
    }

    #[test]
    fn a_pulled_screen_stays_put_and_both_take_input() {
        let mut m = model();
        m.open(9, RIGHT, (300, 100), Some(Point::new(40, 40)));
        m.pull(300);
        m.let_go();
        assert_eq!(m.offset(), 300);
        assert_eq!(m.screens(), vec![(RIGHT, 0), (LEFT, 300)]);
        // Focusing the screen behind does not move the front one.
        m.select(9);
        assert_eq!((m.focused_window(), m.front()), (Some(9), LEFT));
        m.pull(20);
        m.let_go();
        assert_eq!(m.offset(), 0);
        assert_eq!(m.focused_window(), Some(3));
        m.pull(700);
        m.let_go();
        assert_eq!((m.front(), m.offset()), (RIGHT, 0));
        assert_eq!(m.focused_window(), Some(9));
    }

    #[test]
    fn selecting_a_hidden_window_brings_its_screen() {
        let mut m = model();
        m.open(9, RIGHT, (300, 100), None);
        m.select(9);
        assert_eq!(m.front(), RIGHT);
        m.close(9);
        assert_eq!(m.focused_window(), None);
        m.select(1);
        assert_eq!((m.front(), m.focused_window()), (LEFT, Some(1)));
        m.cycle(false);
        assert_eq!(m.focused_window(), Some(2));
        m.cycle(true);
        m.cycle(true);
        assert_eq!(m.focused_window(), Some(3));
    }

    #[test]
    fn only_a_tab_row_accepts_a_drop() {
        let m = model();
        let (one, three) = (id(&m, 1), id(&m, 3));
        let r = m.rect(one).unwrap_or(Rect::new(0, 0, 0, 0));
        assert_eq!(m.tabs_at(Point::new(r.x + 5, r.y + 5), three), Some(one));
        assert_eq!(m.tabs_at(Point::new(r.x + 5, r.y + 60), three), None);
        assert_eq!(m.tabs_at(Point::new(r.x + 5, r.y + 5), one), None);
    }

    #[test]
    fn covered_rear_tabs_do_not_accept_drops() {
        let mut m = model();
        m.open(9, RIGHT, (300, 100), Some(Point::new(100, 290)));
        m.pull(300);
        m.let_go();
        let (rear, moving) = (id(&m, 9), id(&m, 3));
        // Below y=300 the front screen's wallpaper covers the rear window's tab.
        assert_eq!(m.tabs_at(Point::new(120, 310), moving), None);
        // Above y=300 the exposed strip of the rear tab still accepts a drop.
        assert_eq!(m.tabs_at(Point::new(120, 295), moving), Some(rear));
    }
}
