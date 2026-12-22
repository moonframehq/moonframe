//! A GPUI view for [`moonframe_html`]: lays a document out on a background
//! worker and paints its display list directly, with drag selection, copy,
//! select all, link hover and click events, and colors from the app's theme.
//!
//! The view adds no capability the engine refuses: it fetches nothing, runs
//! no script, and never opens a link itself. A click on a link is reported as
//! [`HtmlViewEvent::LinkClicked`] for the owner to check and open.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

// keep-sorted start
mod document;
mod measure;
mod paint;
mod view;
// keep-sorted end

pub use {
    document::HtmlDocument,
    measure::GpuiTextMeasurer,
    view::{HtmlView, HtmlViewEvent},
};

#[cfg(test)]
mod tests {
    use {
        super::paint::ImageTextureCache,
        moonframe_html::{DecodedImage, ImageId},
        std::sync::Arc,
    };

    #[test]
    fn texture_cache_invalidate_detaches_previous_document_images() {
        let mut cache = ImageTextureCache::default();
        let red = DecodedImage {
            width: 1,
            height: 1,
            rgba: Arc::from([255u8, 0, 0, 255].as_slice()),
        };
        let blue = DecodedImage {
            width: 1,
            height: 1,
            rgba: Arc::from([0u8, 0, 255, 255].as_slice()),
        };
        let first = cache.get_or_upload(ImageId(1), &red);
        assert!(first.is_some());
        assert_eq!(cache.active_len(), 1);
        cache.invalidate();
        assert_eq!(cache.active_len(), 0);
        let second = cache.get_or_upload(ImageId(1), &blue);
        assert!(second.is_some());
        if let (Some(a), Some(b)) = (first, second) {
            assert!(!Arc::ptr_eq(&a, &b));
        }
    }

    #[test]
    fn document_key_follows_what_changes_layout() {
        use {
            super::HtmlDocument,
            moonframe_html::{LoadPolicy, RenderInput, Resource, Resources},
        };
        let base = || RenderInput::new("<p>Hello</p>");
        let key = |input: RenderInput| HtmlDocument::new(input).key();
        assert_eq!(key(base()), key(base()));

        let mut sized = base();
        sized.viewport_width = 200.0;
        sized.dark_mode = true;
        assert_eq!(key(base()), key(sized), "the view owns size and scheme");

        let mut styled = base();
        styled.user_css = Arc::from("p { color: red }");
        assert_ne!(key(base()), key(styled));

        let mut text_only = base();
        text_only.policy = LoadPolicy::text_only();
        assert_ne!(key(base()), key(text_only));

        let mut resources = Resources::new();
        resources.insert("cid:a", Resource::Bytes(Arc::from([1u8].as_slice())));
        let mut with_resources = base();
        with_resources.resources = Arc::new(resources);
        assert_ne!(key(base()), key(with_resources));

        let mut app_links = base();
        app_links.link_schemes = moonframe_html::LinkSchemes::App;
        assert_ne!(key(base()), key(app_links));

        let mut defaults = base();
        defaults.default_css = Arc::from("html { color: #eee }");
        assert_ne!(key(base()), key(defaults));

        assert_ne!(
            key(base()),
            HtmlDocument::new(base()).with_theme_colors().key()
        );
    }
}
