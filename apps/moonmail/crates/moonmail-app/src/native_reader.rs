//! Native cross-platform HTML email reader powered by `moonmail-render`
//! (`litehtml`) drawn directly in GPUI.
//!
//! Security invariants:
//! - Sender URLs never become GPUI resources or network fetches.
//! - Local CID images (and user-approved remote images) decode strictly in memory.
//! - Zero JavaScript, zero forms, zero external stylesheets.
//! - Link clicks validate `http://`/`https://` externally and open in the system browser.

// keep-sorted start
mod measure;
mod paint;
// keep-sorted end

use {
    crate::{fonts::ReaderFont, reader_backend::DocumentSlot},
    measure::GpuiTextMeasurer,
    moonframe::{
        Data, HostView,
        gpui_kit::{
            Bounds, ClipboardItem, Context, CursorStyle, FocusHandle, InteractiveElement as _,
            IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
            ParentElement as _, Pixels, Render, ScrollDelta, ScrollEvent, Styled as _, Task,
            Window, base, canvas, div, fill, point, px, size,
        },
    },
    moonmail_render::{DisplayList, LayoutWorker, RenderInput},
    paint::{ImageTextureCache, SelectionRange, extract_selected_text, paint_display_list},
    std::{
        cell::{Cell, RefCell},
        collections::{HashMap, hash_map::DefaultHasher},
        hash::{Hash as _, Hasher as _},
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        },
    },
    tokio::sync::Notify,
};

#[cfg(feature = "capture")]
use moonmail_render::LayoutStats;

static NEXT_SLOT_ID: AtomicU64 = AtomicU64::new(1);

/// Prepared, immutable HTML email document ready for off-UI-thread layout.
pub struct NativeDocument {
    doc_key: u64,
    html: Arc<str>,
    font: ReaderFont,
    #[cfg(test)]
    image_count: usize,
}

impl NativeDocument {
    #[cfg(test)]
    pub(crate) fn image_count(&self) -> usize {
        self.image_count
    }

    #[cfg(test)]
    pub(crate) fn html(&self) -> &str {
        &self.html
    }

    /// Approximate memory retained by this document's HTML and font settings.
    pub fn estimated_bytes(&self) -> usize {
        size_of::<Self>()
            .saturating_add(self.html.len())
            .saturating_add(self.font.family.len())
    }

    pub fn plain(source: &str, font: &ReaderFont) -> Self {
        Self::parse(&crate::page::plain_fragment(source), font)
    }

    pub fn parse(fragment: &str, font: &ReaderFont) -> Self {
        let candidate = crate::page::document(fragment, font);
        let (effective_fragment, full_html) = if moonmail_render::check_html_limits(&candidate)
            .is_ok()
        {
            (None, candidate)
        } else {
            // Keep extracted fallback text bounded so HTML escaping + wrapper
            // always stays comfortably inside MAX_HTML_BYTES and MAX_ELEMENT_DEPTH.
            let extracted = moonmail_render::html_to_plain_text(fragment, 128_000);
            let fallback_text = if extracted.is_empty() {
                "Simplified view: this message exceeded HTML nesting limits.".to_owned()
            } else {
                format!(
                    "[Simplified view: this message exceeded HTML nesting limits.]\n\n{extracted}"
                )
            };
            let plain = crate::page::plain_fragment(&fallback_text);
            let wrapped = crate::page::document(&plain, font);
            (Some(plain), wrapped)
        };
        #[cfg(test)]
        let image_count = count_in_memory_images(effective_fragment.as_deref().unwrap_or(fragment));
        #[cfg(not(test))]
        let _ = effective_fragment;
        let mut hasher = DefaultHasher::new();
        full_html.hash(&mut hasher);
        font.family.hash(&mut hasher);
        font.size.hash(&mut hasher);
        Self {
            doc_key: hasher.finish(),
            html: Arc::from(full_html),
            font: font.clone(),
            #[cfg(test)]
            image_count,
        }
    }

    fn render_input(&self, width: f32, height: f32, dark_mode: bool) -> RenderInput {
        RenderInput {
            html: Arc::clone(&self.html),
            user_css: Arc::from(""),
            cid_images: Arc::new(HashMap::new()),
            default_font_family: crate::fonts::family(&self.font.family).to_owned(),
            default_font_size: f32::from(self.font.size),
            viewport_width: width.max(1.0),
            viewport_height: height.max(1.0),
            dark_mode,
        }
    }
}

#[cfg(test)]
fn count_in_memory_images(fragment: &str) -> usize {
    let mut count = 0usize;
    let lower = fragment.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(pos) = rest.find("<img") {
        rest = &rest[pos + 4..];
        let Some(end) = rest.find('>') else {
            break;
        };
        let attrs = &rest[..end];
        if attrs.contains("src=\"data:image/") || attrs.contains("src='data:image/") {
            count += 1;
        }
        rest = &rest[end + 1..];
    }
    count
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LayoutKey {
    doc_key: u64,
    width_px: u32,
    height_px: u32,
    dark_mode: bool,
}

/// Shared state bridged between `prepaint` (where GPUI reports exact viewport
/// bounds) and `ReaderView` (which drives `LayoutWorker`).
struct PendingResize {
    key: Option<LayoutKey>,
    job_revision: u64,
    doc_revision: u64,
    in_flight_job_revision: u64,
    in_flight_doc_revision: u64,
    in_flight_doc_key: u64,
}

/// GPUI host view drawing a [`NativeDocument`] via [`LayoutWorker`] and
/// direct GPUI primitives.
pub struct ReaderView {
    slot: DocumentSlot,
    slot_id: u64,
    worker: Option<Arc<LayoutWorker>>,
    _wake_task: Option<Task<()>>,
    document: Option<Arc<NativeDocument>>,
    doc_revision: u64,
    rich: bool,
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

impl ReaderView {
    pub fn new(slot: DocumentSlot, props: &Data, cx: &mut Context<Self>) -> Self {
        let slot_id = NEXT_SLOT_ID.fetch_add(1, Ordering::Relaxed);
        let wake = Arc::new(Notify::new());
        let wake_for_worker = Arc::clone(&wake);
        let measurer = Arc::new(GpuiTextMeasurer::new(cx.text_system().clone()));
        let worker = LayoutWorker::start(
            measurer,
            Some(Arc::new(move || wake_for_worker.notify_one())),
        )
        .ok()
        .map(Arc::new);

        let wake_task = worker.as_ref().map(|_| {
            cx.spawn(async move |this, cx| {
                loop {
                    wake.notified().await;
                    let keep_going = this
                        .update(cx, |view, cx| {
                            view.take_ready(cx);
                        })
                        .is_ok();
                    if !keep_going {
                        break;
                    }
                }
            })
        });

        let mut view = Self {
            slot,
            slot_id,
            worker,
            _wake_task: wake_task,
            document: None,
            doc_revision: 0,
            rich: false,
            dark_override: None,
            display_list: None,
            ready_doc_revision: 0,
            ready_job_revision: 0,
            pending: Rc::new(RefCell::new(PendingResize {
                key: None,
                job_revision: 0,
                doc_revision: 0,
                in_flight_job_revision: 0,
                in_flight_doc_revision: 0,
                in_flight_doc_key: 0,
            })),
            textures: Rc::new(RefCell::new(ImageTextureCache::default())),
            viewport_bounds: Rc::new(Cell::new(Bounds::default())),
            scroll_y: 0.0,
            hovered_link: None,
            selection: None,
            selecting: false,
            press_pos: None,
            focus_handle: cx.focus_handle(),
        };
        view.read(props);
        view
    }

    #[cfg(feature = "capture")]
    pub(crate) fn ready_revision_stats(&self, revision: u64) -> Option<(LayoutStats, f32, f32)> {
        if self.ready_doc_revision != revision {
            return None;
        }
        let dl = self.display_list.as_ref()?;
        Some((dl.stats, dl.content_width, dl.content_height))
    }

    #[cfg(feature = "capture")]
    pub(crate) fn ready_feature_counts(&self, revision: u64) -> Option<(usize, usize)> {
        if self.ready_doc_revision != revision {
            return None;
        }
        let dl = self.display_list.as_ref()?;
        let gradients = dl
            .commands
            .iter()
            .filter(|cmd| matches!(cmd, moonmail_render::DrawCommand::LinearGradient { .. }))
            .count();
        let images = dl
            .commands
            .iter()
            .filter(|cmd| matches!(cmd, moonmail_render::DrawCommand::Image { .. }))
            .count();
        Some((gradients, images))
    }

    fn read(&mut self, props: &Data) {
        let revision = props
            .get("revision")
            .and_then(Data::as_i64)
            .unwrap_or_default() as u64;
        let rich = props.get("rich").and_then(Data::as_bool) == Some(true);
        self.dark_override = props.get("dark").and_then(Data::as_bool);

        if revision == 0 {
            self.doc_revision = 0;
            self.rich = false;
            self.document = None;
            self.display_list = None;
            self.textures.borrow_mut().invalidate();
            self.ready_doc_revision = 0;
            self.scroll_y = 0.0;
            self.hovered_link = None;
            self.selection = None;
            {
                let mut state = self.pending.borrow_mut();
                state.key = None;
                state.doc_revision = 0;
                state.in_flight_job_revision = 0;
                state.in_flight_doc_revision = 0;
                state.in_flight_doc_key = 0;
            }
            if let Some(worker) = &self.worker {
                worker.evict_slot(self.slot_id);
            }
            return;
        }

        if revision == self.doc_revision && rich == self.rich && self.document.is_some() {
            return;
        }

        if let Some(doc) = self.slot.read(revision, rich) {
            let changed_doc = self
                .document
                .as_ref()
                .is_none_or(|prev| prev.doc_key != doc.doc_key);
            self.doc_revision = revision;
            self.rich = rich;
            self.document = Some(doc);
            if changed_doc {
                self.scroll_y = 0.0;
                self.hovered_link = None;
                self.selection = None;
                self.selecting = false;
                self.textures.borrow_mut().invalidate();
                {
                    let mut state = self.pending.borrow_mut();
                    state.key = None;
                    state.in_flight_job_revision = 0;
                    state.in_flight_doc_revision = 0;
                    state.in_flight_doc_key = 0;
                }
                if let Some(worker) = &self.worker {
                    worker.evict_slot(self.slot_id);
                }
            }
            self.pending.borrow_mut().doc_revision = revision;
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
                || result.doc_key != doc.doc_key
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

    fn doc_coords(&self, window_pos: moonframe::gpui_kit::Point<Pixels>) -> (f32, f32) {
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
                && let Some(safe) = crate::reader_resources::external_url(href)
            {
                let _ = open::that_detached(safe);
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

impl Drop for ReaderView {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            worker.evict_slot(self.slot_id);
        }
    }
}

impl HostView for ReaderView {
    fn set_props(&mut self, props: &Data, _: &mut Context<Self>) {
        self.read(props);
    }
}

impl Render for ReaderView {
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
            moonframe::gpui_kit::rgb(0x202020)
        } else {
            moonframe::gpui_kit::rgb(0xffffff)
        };
        let selection_color = theme.tokens.colors.accent.opacity(0.28);
        let scrollbar_color = if dark_mode {
            moonframe::gpui_kit::rgba(0xffffff44)
        } else {
            moonframe::gpui_kit::rgba(0x00000038)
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
                        doc_key: doc.doc_key,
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
                        state.in_flight_doc_key = doc.doc_key;
                        let job_rev = state.job_revision;
                        let input = doc.render_input(width, height, dark_mode);
                        drop(state);
                        worker.submit(slot_id, job_rev, doc.doc_key, input);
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
                        window.paint_quad(moonframe::gpui_kit::quad(
                            thumb,
                            moonframe::gpui_kit::Corners::all(px(2.5)),
                            scrollbar_color,
                            px(0.0),
                            moonframe::gpui_kit::transparent_black(),
                            moonframe::gpui_kit::BorderStyle::Solid,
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
                moonframe::gpui_kit::rgba(0x1f242ce8)
            } else {
                moonframe::gpui_kit::rgba(0xf4f6f8f0)
            };
            let pill_fg = if dark_mode {
                moonframe::gpui_kit::rgb(0xe5e7eb)
            } else {
                moonframe::gpui_kit::rgb(0x1f2937)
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

#[cfg(test)]
mod tests {
    use {
        super::{HashMap, NativeDocument, ReaderFont},
        moonmail_render::{FallbackMeasurer, RenderInput, render_once},
        std::sync::Arc,
    };

    #[test]
    fn only_decoded_cid_resources_enter_the_native_image_map() {
        const ONE_BY_ONE_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
        let source = r#"<img src="https://invalid.example/a" alt="Blocked logo"><img src="file:///never"><img src="data:image/png;base64,YQ=="><img src="cid:logo"><span style="display:none">Preview</span>"#;
        let fragment = crate::page::sanitized(
            source,
            HashMap::from([("logo".into(), ONE_BY_ONE_PNG.into())]),
        );
        let doc = NativeDocument::parse(&fragment, &ReaderFont::default());
        assert_eq!(doc.image_count(), 1);
        let input = RenderInput {
            html: Arc::clone(&doc.html),
            user_css: Arc::from(""),
            cid_images: Arc::default(),
            default_font_family: doc.font.family.clone(),
            default_font_size: f32::from(doc.font.size),
            viewport_width: 640.0,
            viewport_height: 480.0,
            dark_mode: false,
        };
        let dl = render_once(&input, Arc::new(FallbackMeasurer));
        assert!(dl.is_ok(), "litehtml render failed: {:?}", dl.err());
        if let Ok(dl) = dl {
            assert_eq!(dl.images.len(), 1);
            let text = dl.plain_text();
            assert!(text.contains("Blocked logo"));
            assert!(!text.contains("Preview"));
            assert!(!doc.html.contains("file:///"));
            assert!(!doc.html.contains("invalid.example"));
        }
    }

    #[test]
    fn native_sanitizer_preserves_safe_external_links_and_blocks_active_content() {
        let source = r#"<script>alert(1)</script><form action="https://evil.example"><input></form><p>Visit <a href="https://example.org/docs">Docs</a> or <a href="javascript:alert(1)">Bad</a> or <a href="file:///etc/passwd">Local</a></p>"#;
        let native_fragment =
            crate::page::sanitize_images_for_native(source, Arc::default(), Arc::default());
        let webkit_fragment = crate::page::sanitize_images(source, Arc::default(), Arc::default());
        assert!(!webkit_fragment.contains("href="));
        assert!(native_fragment.contains(r#"href="https://example.org/docs""#));
        assert!(!native_fragment.contains("<script"));
        assert!(!native_fragment.contains("<form"));
        assert!(!native_fragment.contains("javascript:"));
        assert!(!native_fragment.contains("file:///"));

        let doc = NativeDocument::parse(&native_fragment, &ReaderFont::default());
        let input = RenderInput {
            html: Arc::clone(&doc.html),
            user_css: Arc::from(""),
            cid_images: Arc::default(),
            default_font_family: doc.font.family.clone(),
            default_font_size: f32::from(doc.font.size),
            viewport_width: 640.0,
            viewport_height: 480.0,
            dark_mode: false,
        };
        let dl = render_once(&input, Arc::new(FallbackMeasurer));
        assert!(dl.is_ok(), "litehtml render failed: {:?}", dl.err());
        if let Ok(dl) = dl {
            assert_eq!(dl.links.len(), 1);
            assert_eq!(dl.links[0].href, "https://example.org/docs");
        }
    }

    #[test]
    fn deeply_nested_html_falls_back_to_readable_plain_text() {
        let mut nested = String::with_capacity(600_000);
        for _ in 0..50_000 {
            nested.push_str("<div>");
        }
        nested.push_str("Important message text");
        for _ in 0..50_000 {
            nested.push_str("</div>");
        }
        let doc = NativeDocument::parse(&nested, &ReaderFont::default());
        assert!(doc.html.contains("Simplified view"));
        assert!(doc.html.contains("Important message text"));
        let input = RenderInput {
            html: Arc::clone(&doc.html),
            user_css: Arc::from(""),
            cid_images: Arc::default(),
            default_font_family: doc.font.family.clone(),
            default_font_size: f32::from(doc.font.size),
            viewport_width: 640.0,
            viewport_height: 480.0,
            dark_mode: false,
        };
        let dl = render_once(&input, Arc::new(FallbackMeasurer));
        assert!(dl.is_ok(), "fallback render failed: {:?}", dl.err());
        if let Ok(dl) = dl {
            let text = dl.plain_text();
            assert!(text.contains("Simplified view"));
            assert!(text.contains("Important message text"));
        }
    }

    #[test]
    fn texture_cache_invalidate_detaches_previous_document_images() {
        let mut cache = super::ImageTextureCache::default();
        let red = moonmail_render::DecodedImage {
            width: 1,
            height: 1,
            rgba: Arc::from([255u8, 0, 0, 255].as_slice()),
        };
        let blue = moonmail_render::DecodedImage {
            width: 1,
            height: 1,
            rgba: Arc::from([0u8, 0, 255, 255].as_slice()),
        };
        let first = cache.get_or_upload(moonmail_render::ImageId(1), &red);
        assert!(first.is_some());
        assert_eq!(cache.active_len(), 1);
        cache.invalidate();
        assert_eq!(cache.active_len(), 0);
        let second = cache.get_or_upload(moonmail_render::ImageId(1), &blue);
        assert!(second.is_some());
        if let (Some(a), Some(b)) = (first, second) {
            assert!(!Arc::ptr_eq(&a, &b));
        }
    }

    #[test]
    fn fragment_near_depth_limit_falls_back_after_document_wrapping() {
        // Depth MAX_ELEMENT_DEPTH - 1 passes on the bare fragment, but exceeds
        // MAX_ELEMENT_DEPTH once `page::document` adds `<html><body>`.
        let depth = moonmail_render::MAX_ELEMENT_DEPTH - 1;
        let mut near_limit = String::with_capacity(depth * 12 + 32);
        for _ in 0..depth {
            near_limit.push_str("<div>");
        }
        near_limit.push_str("Near limit payload");
        for _ in 0..depth {
            near_limit.push_str("</div>");
        }
        assert!(moonmail_render::check_html_limits(&near_limit).is_ok());
        let doc = NativeDocument::parse(&near_limit, &ReaderFont::default());
        assert!(moonmail_render::check_html_limits(&doc.html).is_ok());
        assert!(doc.html.contains("Simplified view"));
        assert!(doc.html.contains("Near limit payload"));
        let input = RenderInput {
            html: Arc::clone(&doc.html),
            user_css: Arc::from(""),
            cid_images: Arc::default(),
            default_font_family: doc.font.family.clone(),
            default_font_size: f32::from(doc.font.size),
            viewport_width: 640.0,
            viewport_height: 480.0,
            dark_mode: false,
        };
        let dl = render_once(&input, Arc::new(FallbackMeasurer));
        assert!(dl.is_ok(), "near-limit fallback failed: {:?}", dl.err());
    }
}
