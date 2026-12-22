//! One document ready for [`HtmlView`](crate::HtmlView) to lay out.

use {
    moonframe_html::RenderInput,
    std::hash::{DefaultHasher, Hash as _, Hasher as _},
};

/// An immutable HTML document with its stylesheet, resources, load policy
/// and font, identified by a key over all of them. The view lays it out at
/// whatever size and color scheme it is shown in.
#[derive(Debug)]
pub struct HtmlDocument {
    key: u64,
    input: RenderInput,
}

impl HtmlDocument {
    /// Wrap `input`. Its viewport size and `dark_mode` are ignored: the view
    /// sets them from its bounds and theme.
    pub fn new(input: RenderInput) -> Self {
        let mut hasher = DefaultHasher::new();
        input.html.hash(&mut hasher);
        input.user_css.hash(&mut hasher);
        input.resources.fingerprint().hash(&mut hasher);
        input.policy.hash(&mut hasher);
        input.default_font_family.hash(&mut hasher);
        input.default_font_size.to_bits().hash(&mut hasher);
        Self {
            key: hasher.finish(),
            input,
        }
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
        input
    }
}
