//! Narrow, audited FFI boundary to vendored BSD-3-Clause `litehtml` via `cpp/bridge.h`.
//!
//! This is the only module in `moonframe-html` permitted to use `unsafe`. All
//! callers interact strictly through safe Rust structs in `engine.rs` and `worker.rs`.

#![allow(unsafe_code)]

use {
    crate::{
        images::ImageStore,
        measure::{TextMeasurer, primary_font_family},
        resources::{LoadPolicy, Resources},
        types::{
            BLOCKED_SCHEMES, BorderSide, BorderStyle, Borders, Color, Corners, DrawCommand,
            FontSpec, GradientStop, ImageId, LinkHitRect, LinkSchemes, Rect, RenderError,
            RenderInput, TextRun,
        },
    },
    std::{
        collections::HashMap,
        ffi::c_void,
        ptr::{self, NonNull},
        slice,
        sync::Arc,
    },
    url::Url,
};

#[repr(C)]
struct MmLiteDoc {
    _opaque: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MmColor {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}

impl From<MmColor> for Color {
    fn from(c: MmColor) -> Self {
        Self::rgba(c.r, c.g, c.b, c.a)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MmRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl From<MmRect> for Rect {
    fn from(r: MmRect) -> Self {
        Self::new(r.x, r.y, r.width, r.height)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MmCorners {
    top_left: f32,
    top_right: f32,
    bottom_right: f32,
    bottom_left: f32,
}

impl From<MmCorners> for Corners {
    fn from(c: MmCorners) -> Self {
        Self {
            top_left: c.top_left,
            top_right: c.top_right,
            bottom_right: c.bottom_right,
            bottom_left: c.bottom_left,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MmFontMetrics {
    height: f32,
    ascent: f32,
    descent: f32,
    x_height: f32,
    ch_width: f32,
    line_height: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MmImageInfo {
    id: u64,
    width: f32,
    height: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MmBorderSide {
    width: f32,
    style: u8,
    color: MmColor,
}

impl From<MmBorderSide> for BorderSide {
    fn from(b: MmBorderSide) -> Self {
        Self {
            width: b.width,
            style: BorderStyle::from_u8(b.style),
            color: b.color.into(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MmBorders {
    top: MmBorderSide,
    right: MmBorderSide,
    bottom: MmBorderSide,
    left: MmBorderSide,
    radii: MmCorners,
}

impl From<MmBorders> for Borders {
    fn from(b: MmBorders) -> Self {
        Self {
            top: b.top.into(),
            right: b.right.into(),
            bottom: b.bottom.into(),
            left: b.left.into(),
            radii: b.radii.into(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MmGradientStop {
    offset: f32,
    color: MmColor,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MmViewport {
    width: f32,
    height: f32,
    default_font_size: f32,
    default_font_family: *const u8,
    default_font_family_len: usize,
    dark_mode: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MmHostCallbacks {
    user_data: *mut c_void,
    create_font: extern "C" fn(
        *mut c_void,
        *const u8,
        usize,
        f32,
        i32,
        u8,
        u8,
        MmColor,
        *mut MmFontMetrics,
    ) -> u64,
    text_width: extern "C" fn(*mut c_void, u64, *const u8, usize) -> f32,
    transform_text: extern "C" fn(*mut c_void, u8, *const u8, usize, *mut u8, usize) -> usize,
    load_image: extern "C" fn(*mut c_void, *const u8, usize) -> MmImageInfo,
    get_image_size: extern "C" fn(*mut c_void, u64, *mut f32, *mut f32),
    emit_push_clip: extern "C" fn(*mut c_void, MmRect, MmCorners),
    emit_pop_clip: extern "C" fn(*mut c_void),
    emit_push_opacity: extern "C" fn(*mut c_void, f32),
    emit_pop_opacity: extern "C" fn(*mut c_void),
    emit_solid_rect: extern "C" fn(*mut c_void, MmRect, MmColor, MmCorners, u8),
    emit_linear_gradient:
        extern "C" fn(*mut c_void, MmRect, MmCorners, f32, *const MmGradientStop, usize),
    emit_borders: extern "C" fn(*mut c_void, MmRect, MmBorders),
    emit_box_shadow: extern "C" fn(*mut c_void, MmRect, MmCorners, f32, f32, f32, f32, MmColor, u8),
    emit_text: extern "C" fn(*mut c_void, u64, MmRect, MmColor, u8, *const u8, usize),
    emit_image: extern "C" fn(*mut c_void, u64, MmRect, MmRect, MmCorners),
    emit_link: extern "C" fn(*mut c_void, MmRect, *const u8, usize),
}

unsafe extern "C" {
    fn mm_doc_create(
        html_ptr: *const u8,
        html_len: usize,
        user_css_ptr: *const u8,
        user_css_len: usize,
        default_css_ptr: *const u8,
        default_css_len: usize,
        viewport: MmViewport,
        callbacks: MmHostCallbacks,
    ) -> *mut MmLiteDoc;
    fn mm_doc_destroy(doc: *mut MmLiteDoc);
    fn mm_doc_set_callbacks(doc: *mut MmLiteDoc, callbacks: MmHostCallbacks);
    fn mm_doc_set_viewport(doc: *mut MmLiteDoc, width: f32, height: f32, dark_mode: u8);
    fn mm_doc_needs_reparse_for_viewport(
        doc: *mut MmLiteDoc,
        width: f32,
        height: f32,
        dark_mode: u8,
    ) -> u8;
    fn mm_doc_layout(
        doc: *mut MmLiteDoc,
        width: f32,
        out_content_w: *mut f32,
        out_content_h: *mut f32,
    );
    fn mm_doc_draw(doc: *mut MmLiteDoc, viewport_w: f32, viewport_h: f32);
    fn mm_doc_uses_viewport_units(doc: *const MmLiteDoc) -> u8;
}

/// Host state pinned on the heap so C++ callbacks always see a stable address.
pub(crate) struct HostState {
    pub(crate) measurer: Arc<dyn TextMeasurer>,
    pub(crate) default_font_family: String,
    pub(crate) fonts: HashMap<u64, FontSpec>,
    pub(crate) next_font_id: u64,
    pub(crate) images: ImageStore,
    pub(crate) commands: Vec<DrawCommand>,
    pub(crate) links: Vec<LinkHitRect>,
    pub(crate) root_background: Option<Color>,
    pub(crate) link_schemes: LinkSchemes,
}

impl HostState {
    pub(crate) fn new(
        measurer: Arc<dyn TextMeasurer>,
        default_font_family: String,
        resources: Arc<Resources>,
        policy: LoadPolicy,
        link_schemes: LinkSchemes,
    ) -> Box<Self> {
        Box::new(Self {
            measurer,
            default_font_family,
            fonts: HashMap::new(),
            next_font_id: 1,
            images: ImageStore::new(resources, policy),
            commands: Vec::new(),
            links: Vec::new(),
            root_background: None,
            link_schemes,
        })
    }

    pub(crate) fn clear_draw_output(&mut self) {
        self.commands.clear();
        self.links.clear();
        self.root_background = None;
    }
}

/// Safe RAII owner of a `MmLiteDoc*` plus its pinned `HostState`.
pub(crate) struct RawDoc {
    doc: NonNull<MmLiteDoc>,
    host: Box<HostState>,
}

impl RawDoc {
    pub(crate) fn create(
        input: &RenderInput,
        mut host: Box<HostState>,
    ) -> Result<Self, RenderError> {
        let html: &str = &input.html;
        let user_css: &str = &input.user_css;
        let default_css: &str = &input.default_css;
        let default_font_family: &str = &input.default_font_family;
        // Enforce structural byte, element-count, and nesting-depth bounds
        // before handing untrusted HTML to recursive gumbo/litehtml code.
        crate::limits::check_html_limits(html)?;
        let callbacks = make_callbacks(host.as_mut());
        let viewport = MmViewport {
            width: input.viewport_width.max(1.0),
            height: input.viewport_height.max(1.0),
            default_font_size: input.default_font_size.clamp(6.0, 96.0),
            default_font_family: default_font_family.as_ptr(),
            default_font_family_len: default_font_family.len(),
            dark_mode: u8::from(input.dark_mode),
        };
        // SAFETY: `html`, both stylesheets and `default_font_family` are valid slices for the
        // duration of `mm_doc_create`, and `host` is heap-allocated and outlives `doc`.
        let ptr = unsafe {
            mm_doc_create(
                html.as_ptr(),
                html.len(),
                user_css.as_ptr(),
                user_css.len(),
                default_css.as_ptr(),
                default_css.len(),
                viewport,
                callbacks,
            )
        };
        let doc = NonNull::new(ptr).ok_or(RenderError::ParseFailed)?;
        Ok(Self { doc, host })
    }

    pub(crate) fn host_mut(&mut self) -> &mut HostState {
        &mut self.host
    }

    pub(crate) fn set_viewport(&mut self, width: f32, height: f32, dark_mode: bool) {
        // SAFETY: `self.doc` is valid and uniquely owned.
        unsafe {
            mm_doc_set_viewport(
                self.doc.as_ptr(),
                width.max(1.0),
                height.max(1.0),
                u8::from(dark_mode),
            );
        }
    }

    pub(crate) fn needs_reparse_for_viewport(
        &mut self,
        width: f32,
        height: f32,
        dark_mode: bool,
    ) -> bool {
        // SAFETY: `self.doc` and its callback host pointer remain valid.
        unsafe {
            mm_doc_needs_reparse_for_viewport(
                self.doc.as_ptr(),
                width.max(1.0),
                height.max(1.0),
                u8::from(dark_mode),
            ) != 0
        }
    }

    pub(crate) fn layout(&mut self, width: f32) -> (f32, f32) {
        let mut content_w = 0.0f32;
        let mut content_h = 0.0f32;
        // SAFETY: `self.doc` is valid, `out_*` pointers are valid stack locals, and
        // `self.host` stays pinned at the address registered in callbacks.
        unsafe {
            mm_doc_layout(
                self.doc.as_ptr(),
                width.max(1.0),
                &mut content_w,
                &mut content_h,
            );
        }
        (content_w, content_h)
    }

    pub(crate) fn draw(&mut self, viewport_w: f32, viewport_h: f32) {
        self.host.clear_draw_output();
        // SAFETY: `self.doc` is valid and `self.host` is pinned for all draw callbacks.
        unsafe {
            mm_doc_draw(self.doc.as_ptr(), viewport_w.max(1.0), viewport_h.max(1.0));
        }
    }

    pub(crate) fn uses_viewport_units(&self) -> bool {
        // SAFETY: `self.doc` is valid.
        unsafe { mm_doc_uses_viewport_units(self.doc.as_ptr()) != 0 }
    }
}

impl Drop for RawDoc {
    fn drop(&mut self) {
        // Clear callbacks before destroying the C++ document so nothing can touch `host`
        // after drop begins, then drop `doc` before `host` drops.
        let empty = MmHostCallbacks {
            user_data: ptr::null_mut(),
            create_font: cb_create_font,
            text_width: cb_text_width,
            transform_text: cb_transform_text,
            load_image: cb_load_image,
            get_image_size: cb_get_image_size,
            emit_push_clip: cb_emit_push_clip,
            emit_pop_clip: cb_emit_pop_clip,
            emit_push_opacity: cb_emit_push_opacity,
            emit_pop_opacity: cb_emit_pop_opacity,
            emit_solid_rect: cb_emit_solid_rect,
            emit_linear_gradient: cb_emit_linear_gradient,
            emit_borders: cb_emit_borders,
            emit_box_shadow: cb_emit_box_shadow,
            emit_text: cb_emit_text,
            emit_image: cb_emit_image,
            emit_link: cb_emit_link,
        };
        // SAFETY: `self.doc` is uniquely owned and destroyed exactly once here.
        unsafe {
            mm_doc_set_callbacks(self.doc.as_ptr(), empty);
            mm_doc_destroy(self.doc.as_ptr());
        }
    }
}

fn make_callbacks(host: &mut HostState) -> MmHostCallbacks {
    MmHostCallbacks {
        user_data: ptr::from_mut(host).cast::<c_void>(),
        create_font: cb_create_font,
        text_width: cb_text_width,
        transform_text: cb_transform_text,
        load_image: cb_load_image,
        get_image_size: cb_get_image_size,
        emit_push_clip: cb_emit_push_clip,
        emit_pop_clip: cb_emit_pop_clip,
        emit_push_opacity: cb_emit_push_opacity,
        emit_pop_opacity: cb_emit_pop_opacity,
        emit_solid_rect: cb_emit_solid_rect,
        emit_linear_gradient: cb_emit_linear_gradient,
        emit_borders: cb_emit_borders,
        emit_box_shadow: cb_emit_box_shadow,
        emit_text: cb_emit_text,
        emit_image: cb_emit_image,
        emit_link: cb_emit_link,
    }
}

/// Helper to recover `&mut HostState` from callback `user_data`.
///
/// # Safety
/// `user_data` must be either null or the pinned `Box<HostState>` pointer
/// registered in `MmHostCallbacks` for the active synchronous FFI call.
unsafe fn host_from_ptr<'a>(user_data: *mut c_void) -> Option<&'a mut HostState> {
    if user_data.is_null() {
        return None;
    }
    // SAFETY: Caller guarantees `user_data` points to a live, exclusively borrowed `HostState`.
    Some(unsafe { &mut *user_data.cast::<HostState>() })
}

/// Helper to read a UTF-8 string slice from a C pointer+length pair.
///
/// # Safety
/// `ptr` must be valid for `len` bytes when `len > 0`.
unsafe fn bytes_from_raw<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if ptr.is_null() || len == 0 {
        return &[];
    }
    // SAFETY: Caller guarantees `ptr` is valid for `len` bytes.
    unsafe { slice::from_raw_parts(ptr, len) }
}

extern "C" fn cb_create_font(
    user_data: *mut c_void,
    family_ptr: *const u8,
    family_len: usize,
    size_px: f32,
    weight: i32,
    italic: u8,
    decoration_flags: u8,
    decoration_color: MmColor,
    out_metrics: *mut MmFontMetrics,
) -> u64 {
    // SAFETY: Synchronous callback invoked by `litehtml` with our pinned `HostState`.
    let Some(host) = (unsafe { host_from_ptr(user_data) }) else {
        return 0;
    };
    // SAFETY: `family_ptr` is valid for `family_len` bytes during the call.
    let raw_family = String::from_utf8_lossy(unsafe { bytes_from_raw(family_ptr, family_len) });
    let resolved_family = primary_font_family(&raw_family, &host.default_font_family).to_owned();
    let spec = FontSpec {
        family: resolved_family,
        size_px: if size_px.is_finite() && size_px > 0.0 {
            size_px
        } else {
            12.0
        },
        weight: weight.clamp(100, 900) as u16,
        italic: italic != 0,
        underline: (decoration_flags & 1) != 0,
        line_through: (decoration_flags & 2) != 0,
        overline: (decoration_flags & 4) != 0,
        decoration_color: decoration_color.into(),
    };
    let metrics = host.measurer.font_metrics(&spec);
    if !out_metrics.is_null() {
        // SAFETY: `out_metrics` is a valid C++ stack pointer passed by `MmContainer::create_font`.
        unsafe {
            *out_metrics = MmFontMetrics {
                height: metrics.height,
                ascent: metrics.ascent,
                descent: metrics.descent,
                x_height: metrics.x_height,
                ch_width: metrics.ch_width,
                line_height: metrics.line_height,
            };
        }
    }
    let id = host.next_font_id;
    host.next_font_id = host.next_font_id.saturating_add(1);
    host.fonts.insert(id, spec);
    id
}

extern "C" fn cb_text_width(
    user_data: *mut c_void,
    font_id: u64,
    text_ptr: *const u8,
    text_len: usize,
) -> f32 {
    // SAFETY: Synchronous callback with valid `HostState` and UTF-8 buffer.
    let Some(host) = (unsafe { host_from_ptr(user_data) }) else {
        return 0.0;
    };
    let Some(spec) = host.fonts.get(&font_id) else {
        return 0.0;
    };
    // SAFETY: `text_ptr` is valid for `text_len` bytes during the call.
    let text = String::from_utf8_lossy(unsafe { bytes_from_raw(text_ptr, text_len) });
    host.measurer.text_width(spec, &text)
}

extern "C" fn cb_transform_text(
    _user_data: *mut c_void,
    transform_kind: u8,
    in_ptr: *const u8,
    in_len: usize,
    out_ptr: *mut u8,
    out_cap: usize,
) -> usize {
    // SAFETY: `in_ptr` is valid for `in_len` bytes during the call.
    let input = String::from_utf8_lossy(unsafe { bytes_from_raw(in_ptr, in_len) });
    let transformed = match transform_kind {
        1 => capitalize_words(&input),
        2 => input.to_uppercase(),
        3 => input.to_lowercase(),
        _ => input.into_owned(),
    };
    let bytes = transformed.as_bytes();
    if !out_ptr.is_null() && bytes.len() <= out_cap {
        // SAFETY: `out_ptr` has capacity `out_cap >= bytes.len()` and does not alias `bytes`.
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
        }
    }
    bytes.len()
}

fn capitalize_words(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut new_word = true;
    for ch in input.chars() {
        if ch.is_whitespace() {
            new_word = true;
            out.push(ch);
        } else if new_word {
            new_word = false;
            for up in ch.to_uppercase() {
                out.push(up);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

extern "C" fn cb_load_image(
    user_data: *mut c_void,
    src_ptr: *const u8,
    src_len: usize,
) -> MmImageInfo {
    // SAFETY: Synchronous callback with valid `HostState` and source bytes.
    let Some(host) = (unsafe { host_from_ptr(user_data) }) else {
        return MmImageInfo::default();
    };
    // SAFETY: `src_ptr` is valid for `src_len` bytes during the call.
    let src = String::from_utf8_lossy(unsafe { bytes_from_raw(src_ptr, src_len) });
    match host.images.resolve(&src) {
        Some((id, width, height)) => MmImageInfo {
            id: id.0,
            width,
            height,
        },
        None => MmImageInfo::default(),
    }
}

extern "C" fn cb_get_image_size(
    user_data: *mut c_void,
    image_id: u64,
    out_w: *mut f32,
    out_h: *mut f32,
) {
    // SAFETY: Synchronous callback with valid `HostState`.
    let Some(host) = (unsafe { host_from_ptr(user_data) }) else {
        return;
    };
    let (w, h) = host.images.size_of(ImageId(image_id)).unwrap_or((0.0, 0.0));
    if !out_w.is_null() {
        // SAFETY: `out_w` is a valid stack pointer from C++.
        unsafe {
            *out_w = w;
        }
    }
    if !out_h.is_null() {
        // SAFETY: `out_h` is a valid stack pointer from C++.
        unsafe {
            *out_h = h;
        }
    }
}

extern "C" fn cb_emit_push_clip(user_data: *mut c_void, bounds: MmRect, radii: MmCorners) {
    // SAFETY: Synchronous draw callback with valid `HostState`.
    if let Some(host) = unsafe { host_from_ptr(user_data) } {
        host.commands.push(DrawCommand::PushClip {
            bounds: bounds.into(),
            radii: radii.into(),
        });
    }
}

extern "C" fn cb_emit_pop_clip(user_data: *mut c_void) {
    // SAFETY: Synchronous draw callback with valid `HostState`.
    if let Some(host) = unsafe { host_from_ptr(user_data) } {
        host.commands.push(DrawCommand::PopClip);
    }
}

extern "C" fn cb_emit_push_opacity(user_data: *mut c_void, opacity: f32) {
    // SAFETY: Synchronous draw callback with valid `HostState`.
    if let Some(host) = unsafe { host_from_ptr(user_data) } {
        host.commands
            .push(DrawCommand::PushOpacity(opacity.clamp(0.0, 1.0)));
    }
}

extern "C" fn cb_emit_pop_opacity(user_data: *mut c_void) {
    // SAFETY: Synchronous draw callback with valid `HostState`.
    if let Some(host) = unsafe { host_from_ptr(user_data) } {
        host.commands.push(DrawCommand::PopOpacity);
    }
}

extern "C" fn cb_emit_solid_rect(
    user_data: *mut c_void,
    bounds: MmRect,
    color: MmColor,
    radii: MmCorners,
    is_root: u8,
) {
    // SAFETY: Synchronous draw callback with valid `HostState`.
    if let Some(host) = unsafe { host_from_ptr(user_data) } {
        let color: Color = color.into();
        let is_root = is_root != 0;
        if is_root && !color.is_transparent() {
            host.root_background = Some(color);
        }
        host.commands.push(DrawCommand::SolidRect {
            bounds: bounds.into(),
            color,
            radii: radii.into(),
            is_root,
        });
    }
}

extern "C" fn cb_emit_linear_gradient(
    user_data: *mut c_void,
    bounds: MmRect,
    radii: MmCorners,
    angle_deg: f32,
    stops_ptr: *const MmGradientStop,
    stops_len: usize,
) {
    // SAFETY: Synchronous draw callback with valid `HostState` and gradient stops slice.
    let Some(host) = (unsafe { host_from_ptr(user_data) }) else {
        return;
    };
    if stops_ptr.is_null() || stops_len == 0 {
        return;
    }
    // SAFETY: `stops_ptr` is valid for `stops_len` elements during the call.
    let raw_stops = unsafe { slice::from_raw_parts(stops_ptr, stops_len) };
    let stops = raw_stops
        .iter()
        .map(|s| GradientStop {
            offset: s.offset.clamp(0.0, 1.0),
            color: s.color.into(),
        })
        .collect();
    host.commands.push(DrawCommand::LinearGradient {
        bounds: bounds.into(),
        radii: radii.into(),
        angle_deg,
        stops,
    });
}

extern "C" fn cb_emit_borders(user_data: *mut c_void, bounds: MmRect, borders: MmBorders) {
    // SAFETY: Synchronous draw callback with valid `HostState`.
    if let Some(host) = unsafe { host_from_ptr(user_data) } {
        host.commands.push(DrawCommand::Borders {
            bounds: bounds.into(),
            borders: borders.into(),
        });
    }
}

extern "C" fn cb_emit_box_shadow(
    user_data: *mut c_void,
    bounds: MmRect,
    radii: MmCorners,
    offset_x: f32,
    offset_y: f32,
    blur: f32,
    spread: f32,
    color: MmColor,
    inset: u8,
) {
    // SAFETY: Synchronous draw callback with valid `HostState`.
    if let Some(host) = unsafe { host_from_ptr(user_data) } {
        host.commands.push(DrawCommand::BoxShadow {
            bounds: bounds.into(),
            radii: radii.into(),
            offset_x,
            offset_y,
            blur,
            spread,
            color: color.into(),
            inset: inset != 0,
        });
    }
}

extern "C" fn cb_emit_text(
    user_data: *mut c_void,
    font_id: u64,
    bounds: MmRect,
    color: MmColor,
    rtl: u8,
    text_ptr: *const u8,
    text_len: usize,
) {
    // SAFETY: Synchronous draw callback with valid `HostState` and UTF-8 bytes.
    let Some(host) = (unsafe { host_from_ptr(user_data) }) else {
        return;
    };
    let Some(font) = host.fonts.get(&font_id).cloned() else {
        return;
    };
    // SAFETY: `text_ptr` is valid for `text_len` bytes during the call.
    let text = String::from_utf8_lossy(unsafe { bytes_from_raw(text_ptr, text_len) }).into_owned();
    if text.is_empty() {
        return;
    }
    host.commands.push(DrawCommand::Text(TextRun {
        bounds: bounds.into(),
        text,
        font,
        color: color.into(),
        rtl: rtl != 0,
    }));
}

extern "C" fn cb_emit_image(
    user_data: *mut c_void,
    image_id: u64,
    dest_bounds: MmRect,
    clip_bounds: MmRect,
    radii: MmCorners,
) {
    // SAFETY: Synchronous draw callback with valid `HostState`.
    if let Some(host) = unsafe { host_from_ptr(user_data) } {
        host.commands.push(DrawCommand::Image {
            image_id: ImageId(image_id),
            dest_bounds: dest_bounds.into(),
            clip_bounds: clip_bounds.into(),
            radii: radii.into(),
        });
    }
}

extern "C" fn cb_emit_link(
    user_data: *mut c_void,
    bounds: MmRect,
    href_ptr: *const u8,
    href_len: usize,
) {
    // SAFETY: Synchronous draw callback with valid `HostState` and UTF-8 bytes.
    let Some(host) = (unsafe { host_from_ptr(user_data) }) else {
        return;
    };
    // SAFETY: `href_ptr` is valid for `href_len` bytes during the call.
    let href = String::from_utf8_lossy(unsafe { bytes_from_raw(href_ptr, href_len) });
    if let Some(safe) = safe_href(&href, host.link_schemes) {
        host.links.push(LinkHitRect {
            bounds: bounds.into(),
            href: safe,
        });
    }
}

/// `raw` as a link the document keeps under `schemes`, or `None`.
fn safe_href(raw: &str, schemes: LinkSchemes) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    match (parsed.scheme(), schemes) {
        ("http" | "https" | "mailto", _) => Some(parsed.into()),
        (scheme, LinkSchemes::App) if !BLOCKED_SCHEMES.contains(&scheme) => Some(parsed.into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{LinkSchemes, safe_href};

    #[test]
    fn app_links_keep_own_schemes_but_never_active_or_local_ones() {
        assert_eq!(safe_href("note:Inbox", LinkSchemes::Web), None);
        assert_eq!(
            safe_href(" note:Inbox ", LinkSchemes::App).as_deref(),
            Some("note:Inbox")
        );
        for blocked in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "vbscript:x",
            "data:text/html,<b>x</b>",
            "file:///etc/passwd",
            "blob:https://a.example/1",
            "about:blank",
        ] {
            assert_eq!(safe_href(blocked, LinkSchemes::App), None, "{blocked}");
        }
        assert_eq!(safe_href("relative/page.html", LinkSchemes::App), None);
        assert_eq!(
            safe_href("https://example.org/a", LinkSchemes::Web).as_deref(),
            Some("https://example.org/a")
        );
    }
}
