//! [`HtmlView`]: a GPUI view that lays an [`HtmlDocument`] out on a
//! [`LayoutWorker`] and paints the resulting display list directly.

use {
    crate::{
        HtmlDocument,
        measure::GpuiTextMeasurer,
        paint::{ImageTextureCache, SelectionRange, extract_selected_text, paint_display_list},
    },
    futures::{StreamExt as _, channel::mpsc},
    gpui_kit::{
        BorderStyle, Bounds, ClipboardItem, Context, Corners, CursorStyle, EventEmitter,
        FocusHandle, Focusable, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
        MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render,
        ScrollDelta, ScrollEvent, Styled as _, Task, Window, base, canvas, div, fill, point, px,
        quad, rgb, rgba, size, transparent_black,
    },
    moonframe_html::{DisplayList, LayoutWorker},
    std::{
        cell::{Cell, RefCell},
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
    },
};

static NEXT_SLOT_ID: AtomicU64 = AtomicU64::new(1);

/// What an [`HtmlView`] reports to the entity that owns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HtmlViewEvent {
    /// A click (not a drag) landed on a link. The engine only keeps `http`,
    /// `https` and `mailto` links; the owner decides whether and how to open it.
    LinkClicked(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutKey {
    doc_key: u64,
    width_px: u32,
    height_px: u32,
    dark_mode: bool,
}

/// Shared state bridged between `prepaint` (where GPUI reports exact viewport
/// bounds) and the view (which drives `LayoutWorker`).
#[derive(Default)]
struct PendingResize {
    key: Option<LayoutKey>,
    job_revision: u64,
    doc_revision: u64,
    in_flight_job_revision: u64,
    in_flight_doc_revision: u64,
    in_flight_doc_key: u64,
}

impl PendingResize {
    fn forget_in_flight(&mut self) {
        self.key = None;
        self.in_flight_job_revision = 0;
        self.in_flight_doc_revision = 0;
        self.in_flight_doc_key = 0;
    }
}

/// A scrollable, selectable view of one [`HtmlDocument`].
///
/// Parsing, layout and image decoding run on the view's own worker thread;
/// the view paints whatever display list is ready and wakes when the next
/// one arrives. It draws nothing while idle. Drag selects, the platform's
/// copy and select-all keys work while it has focus, and a click on a link
/// emits [`HtmlViewEvent::LinkClicked`]: the view itself never opens a URL.
pub struct HtmlView {
    slot_id: u64,
    worker: Option<Arc<LayoutWorker>>,
    _wake_task: Option<Task<()>>,
    document: Option<Arc<HtmlDocument>>,
    dark_override: Option<bool>,
    display_list: Option<Arc<DisplayList>>,
    ready_doc_revision: u64,
    ready_job_revision: u64,
    pending: Rc<RefCell<PendingResize>>,
    textures: Rc<RefCell<ImageTextureCache>>,
    viewport_bounds: Rc<Cell<Bounds<Pixels>>>,
    scroll_y: f32,
    hovered_link: Option<String>,
    selection: Option<SelectionRange>,
    selecting: bool,
    press_pos: Option<(f32, f32)>,
    focus_handle: FocusHandle,
}

impl EventEmitter<HtmlViewEvent> for HtmlView {}

impl Focusable for HtmlView {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl HtmlView {
    /// An empty view with its own layout worker, measuring text with the
    /// app's text system so layout matches what is painted.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let slot_id = NEXT_SLOT_ID.fetch_add(1, Ordering::Relaxed);
        let (wake_tx, mut wake_rx) = mpsc::unbounded::<()>();
        let measurer = Arc::new(GpuiTextMeasurer::new(cx.text_system().clone()));
        let worker = LayoutWorker::start(
            measurer,
            Some(Arc::new(move || {
                let _ = wake_tx.unbounded_send(());
            })),
        )
        .ok()
        .map(Arc::new);

        let wake_task = worker.as_ref().map(|_| {
            cx.spawn(async move |this, cx| {
                while wake_rx.next().await.is_some() {
                    // Several results may have landed; one look takes the latest.
                    while wake_rx.try_recv().is_ok() {}
                    let alive = this.update(cx, |view, cx| view.take_ready(cx)).is_ok();
                    if !alive {
                        break;
                    }
                }
            })
        });

        Self {
            slot_id,
            worker,
            _wake_task: wake_task,
            document: None,
            dark_override: None,
            display_list: None,
            ready_doc_revision: 0,
            ready_job_revision: 0,
            pending: Rc::default(),
            textures: Rc::default(),
            viewport_bounds: Rc::new(Cell::new(Bounds::default())),
            scroll_y: 0.0,
            hovered_link: None,
            selection: None,
            selecting: false,
            press_pos: None,
            focus_handle: cx.focus_handle(),
        }
    }

    /// Show `document`, tagged with the caller's `revision` (any number that
    /// grows with each document the caller shows; see [`Self::ready`]).
    ///
    /// A document with the same [`HtmlDocument::key`] keeps the scroll
    /// position, the selection and the parsed tree; a new one starts at the
    /// top. `None` empties the view.
    pub fn set_document(
        &mut self,
        document: Option<Arc<HtmlDocument>>,
        revision: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = document else {
            self.clear();
            cx.notify();
            return;
        };
        let changed_doc = self
            .document
            .as_ref()
            .is_none_or(|prev| prev.key() != document.key());
        self.document = Some(document);
        if changed_doc {
            self.reset_view_state();
            self.pending.borrow_mut().forget_in_flight();
            self.evict();
        }
        self.pending.borrow_mut().doc_revision = revision;
        cx.notify();
    }

    /// Force the color scheme the document is laid out in (`prefers-color-scheme`
    /// and the blank background); `None` follows the app's theme.
    pub fn set_dark_mode(&mut self, dark: Option<bool>, cx: &mut Context<Self>) {
        if self.dark_override != dark {
            self.dark_override = dark;
            cx.notify();
        }
    }

    /// The display list on screen, if any.
    pub fn display_list(&self) -> Option<&Arc<DisplayList>> {
        self.display_list.as_ref()
    }

    /// The display list on screen, if it was laid out for the document set
    /// with `revision` (useful to wait for a document in tests and captures).
    pub fn ready(&self, revision: u64) -> Option<&Arc<DisplayList>> {
        if self.ready_doc_revision != revision {
            return None;
        }
        self.display_list.as_ref()
    }

    fn clear(&mut self) {
        self.document = None;
        self.display_list = None;
        self.ready_doc_revision = 0;
        self.reset_view_state();
        {
            let mut state = self.pending.borrow_mut();
            state.forget_in_flight();
            state.doc_revision = 0;
        }
        self.evict();
    }

    fn reset_view_state(&mut self) {
        self.scroll_y = 0.0;
        self.hovered_link = None;
        self.selection = None;
        self.selecting = false;
        self.textures.borrow_mut().invalidate();
    }

    fn evict(&self) {
        if let Some(worker) = &self.worker {
            worker.evict_slot(self.slot_id);
        }
    }

    fn accept_ready(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        let Some(doc) = &self.document else {
            return false;
        };
        let Some(worker) = &self.worker else {
            return false;
        };
        let Some(result) = worker.latest(self.slot_id) else {
            return false;
        };
        let doc_rev = {
            let state = self.pending.borrow();
            if result.revision <= self.ready_job_revision
                || result.revision != state.in_flight_job_revision
                || result.doc_key != state.in_flight_doc_key
                || result.doc_key != doc.key()
            {
                return false;
            }
            state.in_flight_doc_revision
        };
        // Invalidate/clear cached GPU textures whenever a new display list is accepted
        // because each parsed document restarts its ImageId sequence at 1.
        if let Some(window) = window {
            self.textures.borrow_mut().clear(Some(window), cx);
        } else {
            self.textures.borrow_mut().invalidate();
        }
        self.ready_job_revision = result.revision;
        self.ready_doc_revision = doc_rev;
        self.display_list = Some(result.display_list);
        self.clamp_scroll();
        true
    }

    fn take_ready(&mut self, cx: &mut Context<Self>) {
        if self.accept_ready(None, cx) {
            cx.notify();
        }
    }

    fn max_scroll(&self) -> f32 {
        let viewport_h = f32::from(self.viewport_bounds.get().size.height).max(1.0);
        let content_h = self
            .display_list
            .as_ref()
            .map_or(0.0, |dl| dl.content_height);
        (content_h - viewport_h).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll());
    }

    fn doc_coords(&self, window_pos: Point<Pixels>) -> (f32, f32) {
        let bounds = self.viewport_bounds.get();
        let x = f32::from(window_pos.x) - f32::from(bounds.origin.x);
        let y = f32::from(window_pos.y) - f32::from(bounds.origin.y) + self.scroll_y;
        (x, y)
    }

    fn handle_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (x, y) = self.doc_coords(event.position);
        let mut changed = false;
        if self.selecting
            && let Some(sel) = &mut self.selection
        {
            sel.end = (x, y);
            changed = true;
        }
        let next_link = self
            .display_list
            .as_ref()
            .and_then(|dl| dl.link_at(x, y))
            .map(str::to_owned);
        if next_link != self.hovered_link {
            self.hovered_link = next_link;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        let pos = self.doc_coords(event.position);
        self.press_pos = Some(pos);
        self.selecting = true;
        self.selection = Some(SelectionRange {
            start: pos,
            end: pos,
        });
        cx.notify();
    }

    fn handle_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let pos = self.doc_coords(event.position);
        self.selecting = false;
        let is_click = self.press_pos.is_some_and(|start| {
            let dx = pos.0 - start.0;
            let dy = pos.1 - start.1;
            dx * dx + dy * dy < 16.0
        });
        self.press_pos = None;
        if is_click {
            self.selection = None;
            if let Some(href) = self
                .display_list
                .as_ref()
                .and_then(|dl| dl.link_at(pos.0, pos.1))
            {
                cx.emit(HtmlViewEvent::LinkClicked(href.to_owned()));
            }
            cx.notify();
        }
    }

    fn handle_scroll_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let dy = match event.delta {
            ScrollDelta::Pixels(delta) => f32::from(delta.y),
            ScrollDelta::Lines(delta) => delta.y * 28.0,
        };
        let next = (self.scroll_y - dy).clamp(0.0, self.max_scroll());
        if (next - self.scroll_y).abs() > 0.1 {
            self.scroll_y = next;
            cx.notify();
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = &event.keystroke.modifiers;
        let primary = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        if !primary {
            return;
        }
        match event.keystroke.key.as_str() {
            "c" => {
                if let (Some(dl), Some(sel)) = (&self.display_list, self.selection) {
                    let text = extract_selected_text(dl, sel, window.text_system());
                    if !text.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                }
            },
            "a" => {
                if let Some(dl) = &self.display_list {
                    self.selection = Some(SelectionRange {
                        start: (0.0, 0.0),
                        end: (dl.content_width.max(dl.viewport_width), dl.content_height),
                    });
                    cx.notify();
                }
            },
            _ => {},
        }
    }
}

impl Drop for HtmlView {
    fn drop(&mut self) {
        self.evict();
    }
}

impl Render for HtmlView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Pull any completed display list immediately (important during headless draws and resizes).
        if !self.accept_ready(Some(window), cx) {
            self.textures.borrow_mut().flush_stale(window, cx);
        }

        let theme = base::Theme::global(cx);
        let dark_mode = self
            .dark_override
            .unwrap_or(theme.tokens.colors.background.l < 0.5);
        let fallback_bg = if dark_mode {
            rgb(0x202020)
        } else {
            rgb(0xffffff)
        };
        let selection_color = theme.tokens.colors.accent.opacity(0.28);
        let scrollbar_color = if dark_mode {
            rgba(0xffffff44)
        } else {
            rgba(0x00000038)
        };

        let doc = self.document.clone();
        let worker = self.worker.clone();
        let slot_id = self.slot_id;
        let pending = Rc::clone(&self.pending);
        let viewport_bounds = Rc::clone(&self.viewport_bounds);
        let display_list = self.display_list.clone();
        let textures = Rc::clone(&self.textures);
        let scroll_y = self.scroll_y;
        let selection = self.selection;

        let cursor = if self.hovered_link.is_some() {
            CursorStyle::PointingHand
        } else {
            CursorStyle::IBeam
        };

        let surface = canvas(
            move |bounds, _window, _cx| {
                viewport_bounds.set(bounds);
                let width = f32::from(bounds.size.width).max(1.0);
                let height = f32::from(bounds.size.height).max(1.0);
                if let (Some(doc), Some(worker)) = (&doc, &worker) {
                    let next_key = LayoutKey {
                        doc_key: doc.key(),
                        width_px: width.round() as u32,
                        height_px: height.round() as u32,
                        dark_mode,
                    };
                    let mut state = pending.borrow_mut();
                    if state.key != Some(next_key) {
                        state.key = Some(next_key);
                        state.job_revision = state.job_revision.saturating_add(1);
                        state.in_flight_job_revision = state.job_revision;
                        state.in_flight_doc_revision = state.doc_revision;
                        state.in_flight_doc_key = doc.key();
                        let job_rev = state.job_revision;
                        let input = doc.render_input(width, height, dark_mode);
                        drop(state);
                        worker.submit(slot_id, job_rev, doc.key(), input);
                    }
                }
            },
            move |bounds, (), window, cx| {
                window.paint_quad(fill(bounds, fallback_bg));
                if let Some(dl) = &display_list {
                    let mut tex = textures.borrow_mut();
                    paint_display_list(
                        dl,
                        bounds,
                        scroll_y,
                        selection,
                        selection_color,
                        &mut tex,
                        window,
                        cx,
                    );
                    // Draw a minimal overlay scrollbar thumb when content overflows.
                    let view_h = f32::from(bounds.size.height).max(1.0);
                    if dl.content_height > view_h + 1.0 {
                        let ratio = (view_h / dl.content_height).clamp(0.06, 1.0);
                        let thumb_h = (view_h * ratio).max(24.0);
                        let max_scroll = (dl.content_height - view_h).max(1.0);
                        let thumb_y = (scroll_y / max_scroll) * (view_h - thumb_h);
                        let thumb = Bounds::new(
                            point(bounds.right() - px(8.0), bounds.top() + px(thumb_y)),
                            size(px(5.0), px(thumb_h)),
                        );
                        window.paint_quad(quad(
                            thumb,
                            Corners::all(px(2.5)),
                            scrollbar_color,
                            px(0.0),
                            transparent_black(),
                            BorderStyle::Solid,
                        ));
                    }
                }
            },
        )
        .size_full();

        let mut container = div()
            .relative()
            .size_full()
            .track_focus(&self.focus_handle)
            .cursor(cursor)
            .on_mouse_move(cx.listener(|this, event, _, cx| {
                this.handle_mouse_move(event, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    this.handle_mouse_down(event, window, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event, _, cx| {
                    this.handle_mouse_up(event, cx);
                }),
            )
            .on_scroll(cx.listener(|this, event, _, cx| {
                this.handle_scroll_wheel(event, cx);
            }))
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.handle_key_down(event, window, cx);
            }))
            .child(surface);

        if let Some(url) = &self.hovered_link {
            let pill_bg = if dark_mode {
                rgba(0x1f242ce8)
            } else {
                rgba(0xf4f6f8f0)
            };
            let pill_fg = if dark_mode {
                rgb(0xe5e7eb)
            } else {
                rgb(0x1f2937)
            };
            container = container.child(
                div()
                    .absolute()
                    .left(px(8.0))
                    .bottom(px(8.0))
                    .max_w(px(520.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .bg(pill_bg)
                    .text_color(pill_fg)
                    .text_size(px(11.0))
                    .overflow_hidden()
                    .child(url.clone()),
            );
        }

        container
    }
}
