//! A word drawn larger or smaller than the line it is in, as a chat's agent
//! asks for with `:big[214 of 214]`: `chat-markdown` writes each word as a
//! picture, `![214](size:big "size")`, so a long span still wraps between
//! its words. The document names one of a few steps, never a size of its
//! own, so one word cannot fill the window.

use gpui_kit::{
    component::text::{
        InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
        markdown_ast::Node,
    },
    *,
};

const SIZED: &str = "moonframe-sized";
/// The title that marks a picture as one.
const TITLE: &str = "size";
const SCHEME: &str = "size:";

/// How much larger or smaller than the text around it a word reads.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    name: &'static str,
    /// The word's size, as a multiple of the text's.
    scale: f32,
    /// Its line height, in its own size: larger words keep tighter lines.
    line: f32,
}

const STEPS: &[Step] = &[
    Step {
        name: "small",
        scale: 0.85,
        line: 1.6,
    },
    Step {
        name: "big",
        scale: 1.35,
        line: 1.3,
    },
    Step {
        name: "huge",
        scale: 2.0,
        line: 1.15,
    },
    Step {
        name: "giant",
        scale: 3.0,
        line: 1.15,
    },
];

#[derive(Clone)]
struct Word {
    text: SharedString,
    step: Step,
    /// Another word of the span follows: the space between them grows too.
    more: bool,
}

/// The word `node` draws, if it is a picture marked as a sized word.
fn word(node: &Node) -> Option<Word> {
    let Node::Image(image) = node else {
        return None;
    };
    if image.title.as_deref() != Some(TITLE) {
        return None;
    }
    let name = image.url.strip_prefix(SCHEME)?;
    let (name, more) = match name.strip_suffix('+') {
        Some(name) => (name, true),
        None => (name, false),
    };
    let step = *STEPS.iter().find(|step| step.name == name)?;
    Some(Word {
        text: image.alt.clone().into(),
        step,
        more,
    })
}

/// Whether `node` is a word drawn at its own size.
pub(super) fn is_sized(node: &Node) -> bool {
    word(node).is_some()
}

pub(super) struct Sized;

impl MarkdownPlugin for Sized {
    fn name(&self) -> &str {
        SIZED
    }

    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let word = word(node)?;
        let text = word.text.to_string();
        // Copied as the word itself, not as the picture that stands for it.
        Some(
            MarkdownNode::new(SIZED, word)
                .text(text.clone())
                .markdown(text),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        window: &mut Window,
        _: &mut App,
    ) -> Option<InlineElement> {
        let word = node.data::<Word>()?;
        let style = context.text_style();
        let size = context.font_size() * word.step.scale;
        let line = (size * word.step.line).round();
        let mut font = style.font();
        if word.step.scale > 1.0 {
            font.weight = FontWeight(font.weight.0.max(FontWeight::SEMIBOLD.0));
        }
        let text = window.text_system();
        let id = text.resolve_font(&font);
        // As text is painted: its height is centred in its line.
        let ascent = text.ascent(id, size);
        let descent = text.descent(id, size).abs();
        let baseline = (line - ascent - descent) / 2.0 + ascent;
        let space = if word.more {
            (size - context.font_size()).max(px(0.)) * 0.25
        } else {
            px(0.)
        };
        Some(
            InlineElement::new(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .font(font)
                    .text_size(size)
                    .line_height(line)
                    .text_color(style.color)
                    .pr(space)
                    .child(word.text.clone()),
            )
            .with_baseline(baseline),
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{STEPS, word},
        gpui_kit::component::text::markdown_ast::{Image, Node},
    };

    fn picture(url: &str, title: Option<&str>) -> Node {
        Node::Image(Image {
            position: None,
            alt: "260".to_owned(),
            url: url.to_owned(),
            title: title.map(str::to_owned),
        })
    }

    #[test]
    fn a_word_is_drawn_at_a_named_step_only() {
        for step in STEPS {
            let sized = word(&picture(&format!("size:{}", step.name), Some("size"))).unwrap();
            assert_eq!(sized.step, *step);
            assert!(!sized.more);
        }
        assert!(word(&picture("size:big+", Some("size"))).unwrap().more);
        for (url, title) in [
            ("size:900", Some("size")),
            ("size:big", None),
            ("photo.png", Some("size")),
        ] {
            assert!(word(&picture(url, title)).is_none(), "{url} {title:?}");
        }
    }
}
