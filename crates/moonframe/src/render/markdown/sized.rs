//! A word drawn larger or smaller than the line it is in, or in a color, as
//! a chat's agent asks for with `:big[214 of 214]` or `:green[pass]`:
//! `chat-markdown` writes each word as a picture, `![214](size:big "size")`
//! or `![pass](size:big.green.bold "size")`, so a long span still wraps
//! between its words. The document names one of a few steps and hues, never
//! a size or color of its own, so one word cannot fill the window or vanish
//! into its background.

use {
    super::hue::Hue,
    gpui_kit::{
        component::{
            ActiveTheme as _,
            text::{
                InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext,
                MarkdownPlugin, markdown_ast::Node,
            },
        },
        *,
    },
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
    /// None at the size of the text around it.
    step: Option<&'static Step>,
    hue: Option<Hue>,
    bold: bool,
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
    let mut word = Word {
        text: image.alt.clone().into(),
        step: None,
        hue: None,
        bold: false,
        more,
    };
    for part in name.split('.') {
        if part == "bold" {
            word.bold = true;
        } else if let Some(hue) = Hue::named(part) {
            word.hue = Some(hue);
        } else {
            word.step = Some(STEPS.iter().find(|step| step.name == part)?);
        }
    }
    Some(word)
}

/// Whether `node` is a word drawn at its own size or in its own color.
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
        cx: &mut App,
    ) -> Option<InlineElement> {
        let word = node.data::<Word>()?;
        let style = context.text_style();
        let (size, line) = match word.step {
            Some(step) => {
                let size = context.font_size() * step.scale;
                (size, (size * step.line).round())
            },
            None => (context.font_size(), context.line_height()),
        };
        let mut font = style.font();
        if word.step.is_some_and(|step| step.scale > 1.0) {
            font.weight = FontWeight(font.weight.0.max(FontWeight::SEMIBOLD.0));
        }
        if word.bold {
            font.weight = FontWeight(font.weight.0.max(FontWeight::BOLD.0));
        }
        let color = match word.hue {
            Some(hue) => hue.on(style.color, cx.theme()),
            None => style.color,
        };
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
                    .text_color(color)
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
        super::{super::hue::Hue, STEPS, word},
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
            assert_eq!(sized.step, Some(step));
            assert!(!sized.more);
        }
        assert!(word(&picture("size:big+", Some("size"))).unwrap().more);
        let word_of = |url| word(&picture(url, Some("size"))).unwrap();
        let green = word_of("size:green.bold+");
        assert_eq!((green.step, green.hue), (None, Hue::named("green")));
        assert!(green.bold && green.more);
        let both = word_of("size:big.red");
        assert_eq!(
            (both.step.map(|step| step.name), both.hue),
            (Some("big"), Hue::named("red"))
        );
        assert!(!both.bold);
        for (url, title) in [
            ("size:", Some("size")),
            ("size:big.beige", Some("size")),
            ("size:900", Some("size")),
            ("size:big", None),
            ("photo.png", Some("size")),
        ] {
            assert!(word(&picture(url, title)).is_none(), "{url} {title:?}");
        }
    }
}
