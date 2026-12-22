//! One document ready for [`HtmlView`](crate::HtmlView) to lay out.

use {
    moonframe_html::RenderInput,
    std::{
        hash::{DefaultHasher, Hash as _, Hasher as _},
        sync::Arc,
    },
};

/// An immutable HTML document with its stylesheet, resources, load policy
/// and font, identified by a key over all of them. The view lays it out at
/// whatever size and color scheme it is shown in.
#[derive(Debug)]
pub struct HtmlDocument {
    key: u64,
    input: RenderInput,
    theme_colors: bool,
}

/// Text and link colors for a dark view, beneath the document's own: a
/// fragment with no colors of its own stays readable on the dark ground.
const DARK_DEFAULTS: &str = "html { color: #e6e6e6; } a:link { color: #8ab4f8; }";

impl HtmlDocument {
    /// Wrap `input`. Its viewport size and `dark_mode` are ignored: the view
    /// sets them from its bounds and theme.
    pub fn new(input: RenderInput) -> Self {
        let mut hasher = DefaultHasher::new();
        input.html.hash(&mut hasher);
        input.user_css.hash(&mut hasher);
        input.default_css.hash(&mut hasher);
        input.link_schemes.hash(&mut hasher);
        input.resources.fingerprint().hash(&mut hasher);
        input.policy.hash(&mut hasher);
        input.default_font_family.hash(&mut hasher);
        input.default_font_size.to_bits().hash(&mut hasher);
        Self {
            key: hasher.finish(),
            input,
            theme_colors: false,
        }
    }

    /// Gives text and links colors that read on the view's dark ground,
    /// beneath any the document sets, for HTML that brings no colors of its
    /// own (an agent's fragment). Replaces `default_css` in dark mode.
    pub fn with_theme_colors(mut self) -> Self {
        let mut hasher = DefaultHasher::new();
        self.key.hash(&mut hasher);
        true.hash(&mut hasher);
        self.key = hasher.finish();
        self.theme_colors = true;
        self
    }

    /// Equal for documents that lay out the same; the view keeps its scroll
    /// and selection, and the worker its parsed tree, while it stays equal.
    pub fn key(&self) -> u64 {
        self.key
    }

    pub fn input(&self) -> &RenderInput {
        &self.input
    }

    pub(crate) fn render_input(&self, width: f32, height: f32, dark_mode: bool) -> RenderInput {
        let mut input = self.input.clone();
        input.viewport_width = width.max(1.0);
        input.viewport_height = height.max(1.0);
        input.dark_mode = dark_mode;
        if self.theme_colors && dark_mode {
            input.default_css = Arc::from(DARK_DEFAULTS);
        }
        input
    }
}
