//! Native cross-platform HTML email reader: Moonmail's documents shown in a
//! [`moonframe_html_view::HtmlView`], laid out by `moonframe-html` (`litehtml`).
//!
//! Security invariants:
//! - Sender URLs never become GPUI resources or network fetches.
//! - Local CID images (and user-approved remote images) are inlined as
//!   `data:` URIs by `page` and decode strictly in memory.
//! - Zero JavaScript, zero forms, zero external stylesheets.
//! - Link clicks validate `http://`/`https://` externally and open in the system browser.

use {
    crate::{fonts::ReaderFont, reader_backend::DocumentSlot},
    moonframe::{
        Data, HostView,
        gpui_kit::{AppContext as _, Context, Entity, IntoElement, Render, Subscription, Window},
    },
    moonframe_html::RenderInput,
    moonframe_html_view::{HtmlDocument, HtmlView, HtmlViewEvent},
    std::sync::Arc,
};

#[cfg(feature = "capture")]
use moonframe::gpui_kit::App;
#[cfg(feature = "capture")]
use moonframe_html::LayoutStats;

/// Prepared, immutable HTML email document ready for off-UI-thread layout.
pub struct NativeDocument {
    document: Arc<HtmlDocument>,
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
        let (effective_fragment, full_html) = if moonframe_html::check_html_limits(&candidate)
            .is_ok()
        {
            (None, candidate)
        } else {
            // Keep extracted fallback text bounded so HTML escaping + wrapper
            // always stays comfortably inside MAX_HTML_BYTES and MAX_ELEMENT_DEPTH.
            let extracted = moonframe_html::html_to_plain_text(fragment, 128_000);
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
        let html: Arc<str> = Arc::from(full_html);
        Self {
            document: Arc::new(HtmlDocument::new(render_input(&html, font))),
            html,
            font: font.clone(),
            #[cfg(test)]
            image_count,
        }
    }
}

/// The engine's input for a reader document: no stylesheet or resources of
/// its own (`page` inlines both), Moonmail's reader font.
fn render_input(html: &Arc<str>, font: &ReaderFont) -> RenderInput {
    let mut input = RenderInput::new(Arc::clone(html));
    input.default_font_family = crate::fonts::family(&font.family).to_owned();
    input.default_font_size = f32::from(font.size);
    input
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

/// Host view showing the document slot's current [`NativeDocument`] in an
/// [`HtmlView`], and opening the links clicked in it.
pub struct ReaderView {
    slot: DocumentSlot,
    html: Entity<HtmlView>,
    _links: Subscription,
    doc_revision: u64,
    rich: bool,
    has_document: bool,
}

impl ReaderView {
    pub fn new(slot: DocumentSlot, props: &Data, cx: &mut Context<Self>) -> Self {
        let html = cx.new(HtmlView::new);
        let links = cx.subscribe(&html, |_, _, event: &HtmlViewEvent, _| {
            let HtmlViewEvent::LinkClicked(href) = event;
            if let Some(safe) = crate::reader_resources::external_url(href) {
                let _ = open::that_detached(safe);
            }
        });
        let mut view = Self {
            slot,
            html,
            _links: links,
            doc_revision: 0,
            rich: false,
            has_document: false,
        };
        view.read(props, cx);
        view
    }

    #[cfg(feature = "capture")]
    pub(crate) fn ready_revision_stats(
        &self,
        revision: u64,
        cx: &App,
    ) -> Option<(LayoutStats, f32, f32)> {
        let dl = self.html.read(cx).ready(revision)?;
        Some((dl.stats, dl.content_width, dl.content_height))
    }

    #[cfg(feature = "capture")]
    pub(crate) fn ready_feature_counts(&self, revision: u64, cx: &App) -> Option<(usize, usize)> {
        let dl = self.html.read(cx).ready(revision)?;
        let gradients = dl
            .commands
            .iter()
            .filter(|cmd| matches!(cmd, moonframe_html::DrawCommand::LinearGradient { .. }))
            .count();
        let images = dl
            .commands
            .iter()
            .filter(|cmd| matches!(cmd, moonframe_html::DrawCommand::Image { .. }))
            .count();
        Some((gradients, images))
    }

    fn read(&mut self, props: &Data, cx: &mut Context<Self>) {
        let revision = props
            .get("revision")
            .and_then(Data::as_i64)
            .unwrap_or_default() as u64;
        let rich = props.get("rich").and_then(Data::as_bool) == Some(true);
        let dark = props.get("dark").and_then(Data::as_bool);
        self.html
            .update(cx, |view, cx| view.set_dark_mode(dark, cx));

        if revision == 0 {
            self.doc_revision = 0;
            self.rich = false;
            self.has_document = false;
            self.html
                .update(cx, |view, cx| view.set_document(None, 0, cx));
            return;
        }

        if revision == self.doc_revision && rich == self.rich && self.has_document {
            return;
        }

        if let Some(doc) = self.slot.read(revision, rich) {
            self.doc_revision = revision;
            self.rich = rich;
            self.has_document = true;
            let document = Arc::clone(&doc.document);
            self.html.update(cx, |view, cx| {
                view.set_document(Some(document), revision, cx)
            });
        }
    }
}

impl HostView for ReaderView {
    fn set_props(&mut self, props: &Data, cx: &mut Context<Self>) {
        self.read(props, cx);
    }
}

impl Render for ReaderView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.html.clone()
    }
}

#[cfg(test)]
mod tests {
    use {
        super::{NativeDocument, ReaderFont},
        moonframe_html::{FallbackMeasurer, RenderInput, render_once},
        std::{collections::HashMap, sync::Arc},
    };

    fn test_input(doc: &NativeDocument) -> RenderInput {
        let mut input = RenderInput::new(Arc::clone(&doc.html));
        input.default_font_family = doc.font.family.clone();
        input.default_font_size = f32::from(doc.font.size);
        input.viewport_width = 640.0;
        input.viewport_height = 480.0;
        input
    }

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
        let input = test_input(&doc);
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
        let input = test_input(&doc);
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
        let input = test_input(&doc);
        let dl = render_once(&input, Arc::new(FallbackMeasurer));
        assert!(dl.is_ok(), "fallback render failed: {:?}", dl.err());
        if let Ok(dl) = dl {
            let text = dl.plain_text();
            assert!(text.contains("Simplified view"));
            assert!(text.contains("Important message text"));
        }
    }

    #[test]
    fn fragment_near_depth_limit_falls_back_after_document_wrapping() {
        // Depth MAX_ELEMENT_DEPTH - 1 passes on the bare fragment, but exceeds
        // MAX_ELEMENT_DEPTH once `page::document` adds `<html><body>`.
        let depth = moonframe_html::MAX_ELEMENT_DEPTH - 1;
        let mut near_limit = String::with_capacity(depth * 12 + 32);
        for _ in 0..depth {
            near_limit.push_str("<div>");
        }
        near_limit.push_str("Near limit payload");
        for _ in 0..depth {
            near_limit.push_str("</div>");
        }
        assert!(moonframe_html::check_html_limits(&near_limit).is_ok());
        let doc = NativeDocument::parse(&near_limit, &ReaderFont::default());
        assert!(moonframe_html::check_html_limits(&doc.html).is_ok());
        assert!(doc.html.contains("Simplified view"));
        assert!(doc.html.contains("Near limit payload"));
        let input = test_input(&doc);
        let dl = render_once(&input, Arc::new(FallbackMeasurer));
        assert!(dl.is_ok(), "near-limit fallback failed: {:?}", dl.err());
    }
}
