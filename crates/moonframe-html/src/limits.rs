//! Structural complexity guards enforced before HTML reaches `gumbo`/`litehtml`.
//!
//! Because `gumbo` (tree destruction) and `litehtml` (DOM construction, layout,
//! and drawing) walk the element tree recursively, an attacker-supplied document
//! with tens of thousands of nested `<div>` elements could overflow the layout
//! worker's stack. This single-pass iterative scanner rejects documents that
//! exceed safe byte, element-count, or nesting-depth bounds before any C/C++
//! parser sees them.

use std::fmt;

/// Maximum HTML input length accepted by the native renderer (2 MiB).
pub const MAX_HTML_BYTES: usize = 2 * 1024 * 1024;
/// Maximum HTML element nesting depth accepted before `litehtml` parsing.
/// 256 frames stays well under 10% of the 2 MiB layout worker stack while
/// allowing complex real-world newsletter table layouts.
pub const MAX_ELEMENT_DEPTH: usize = 256;
/// Maximum total HTML elements accepted per document.
pub const MAX_ELEMENT_COUNT: usize = 16_384;
/// Maximum nested clip depth emitted by `litehtml` and painted by GPUI.
pub const MAX_CLIP_DEPTH: usize = 64;
/// Maximum nesting of `(`, `[` and `{` in a `<style>` element or a tag's
/// attributes: `litehtml`'s CSS parser recurses once per level, and a
/// stylesheet needs a handful (`calc(var(--a, calc(1px)))`).
pub const MAX_CSS_NESTING: usize = 32;
/// Maximum `<` followed by a letter anywhere in a document, comments and
/// attributes included: what the parser could make elements of whatever the
/// scanner reads (Outlook's conditional comments hold whole tables).
pub const MAX_START_TAGS: usize = 2 * MAX_ELEMENT_COUNT;

/// Reason an HTML document was rejected by [`check_html_limits`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HtmlLimitError {
    Bytes { bytes: usize, limit: usize },
    Depth { depth: usize, limit: usize },
    Elements { count: usize, limit: usize },
    CssNesting { depth: usize, limit: usize },
}

impl fmt::Display for HtmlLimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bytes { bytes, limit } => {
                write!(f, "HTML document is {bytes} bytes (limit {limit})")
            },
            Self::Depth { depth, limit } => {
                write!(f, "HTML nesting depth reached {depth} (limit {limit})")
            },
            Self::Elements { count, limit } => {
                write!(f, "HTML element count reached {count} (limit {limit})")
            },
            Self::CssNesting { depth, limit } => {
                write!(f, "CSS nesting reached {depth} (limit {limit})")
            },
        }
    }
}

impl std::error::Error for HtmlLimitError {}

/// Small inline ASCII tag name (lowercased) to keep the scanner allocation-free per tag.
#[derive(Clone, Copy, PartialEq, Eq)]
struct TagName {
    buf: [u8; 24],
    len: u8,
}

impl TagName {
    fn from_bytes(bytes: &[u8]) -> Self {
        let mut buf = [0u8; 24];
        let len = bytes.len().min(buf.len());
        for (dst, src) in buf[..len].iter_mut().zip(&bytes[..len]) {
            *dst = src.to_ascii_lowercase();
        }
        Self {
            buf,
            len: len as u8,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.buf[..usize::from(self.len)]
    }
}

/// Validate `html` in a single non-recursive pass before handing it to `litehtml`.
pub fn check_html_limits(html: &str) -> Result<(), HtmlLimitError> {
    if html.len() > MAX_HTML_BYTES {
        return Err(HtmlLimitError::Bytes {
            bytes: html.len(),
            limit: MAX_HTML_BYTES,
        });
    }

    let bytes = html.as_bytes();
    check_start_tags(bytes)?;
    let len = bytes.len();
    let mut i = 0usize;
    let mut element_count = 0usize;
    let mut stack: Vec<TagName> = Vec::with_capacity(64);

    while i < len {
        let Some(rel) = bytes[i..].iter().position(|&b| b == b'<') else {
            break;
        };
        i += rel + 1;
        if i >= len {
            break;
        }

        match bytes[i] {
            b'!' => {
                if bytes[i..].starts_with(b"!--") {
                    i = skip_comment(bytes, i + 3);
                } else if bytes[i..].starts_with(b"![CDATA[") && in_foreign_content(&stack) {
                    // Outside SVG and MathML the parser reads CDATA as a
                    // bogus comment that ends at the first `>`.
                    i += 8;
                    i = skip_until_seq(bytes, i, b"]]>");
                } else {
                    i = skip_to_gt(bytes, i + 1);
                }
            },
            b'?' => {
                i = skip_to_gt(bytes, i + 1);
            },
            b'/' => {
                i += 1;
                let start = i;
                while i < len && is_tag_char(bytes[i]) {
                    i += 1;
                }
                if i > start {
                    let closing = TagName::from_bytes(&bytes[start..i]);
                    if let Some(pos) = stack.iter().rposition(|t| *t == closing) {
                        stack.truncate(pos);
                    }
                }
                i = skip_to_gt(bytes, i);
            },
            b if b.is_ascii_alphabetic() => {
                let start = i;
                while i < len && is_tag_char(bytes[i]) {
                    i += 1;
                }
                let tag = TagName::from_bytes(&bytes[start..i]);
                let (next_i, self_closing) = scan_tag_end(bytes, i, true)?;
                i = next_i;

                element_count += 1;
                if element_count > MAX_ELEMENT_COUNT {
                    return Err(HtmlLimitError::Elements {
                        count: element_count,
                        limit: MAX_ELEMENT_COUNT,
                    });
                }

                let name = tag.as_bytes();
                if is_breakout_element(name) {
                    leave_foreign_content(&mut stack);
                }
                // The parser honours `<x/>` only in SVG and MathML; on an
                // HTML element it opens it like `<x>`.
                if is_void_element(name) || (self_closing && in_foreign_content(&stack)) {
                    continue;
                }

                auto_close_optional(&mut stack, name);

                // In SVG and MathML they are elements like any other.
                if matches!(name, b"style" | b"script") && !in_foreign_content(&stack) {
                    if stack.len() + 1 > MAX_ELEMENT_DEPTH {
                        return Err(HtmlLimitError::Depth {
                            depth: stack.len() + 1,
                            limit: MAX_ELEMENT_DEPTH,
                        });
                    }
                    let end = skip_raw_text_element(bytes, i, name);
                    if name == b"style" {
                        check_css_nesting(&bytes[i..end])?;
                    }
                    i = end;
                    continue;
                }

                stack.push(tag);
                if stack.len() > MAX_ELEMENT_DEPTH {
                    return Err(HtmlLimitError::Depth {
                        depth: stack.len(),
                        limit: MAX_ELEMENT_DEPTH,
                    });
                }
            },
            _ => {},
        }
    }

    Ok(())
}

/// `html` as a document of its plain text, for one over the limits or one
/// the renderer refuses; it is always within them. The text keeps its
/// entities, so only `<` and `>` need escaping.
pub fn plain_text_document(html: &str) -> String {
    let text = html_to_plain_text(html, 128_000);
    let mut escaped = String::with_capacity(text.len() + 64);
    escaped.push_str("<pre style=\"white-space:pre-wrap;font-family:inherit\">");
    for ch in text.chars() {
        match ch {
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(ch),
        }
    }
    escaped.push_str("</pre>");
    escaped
}

/// Extract bounded, readable plain text from raw/sanitized HTML in linear time
/// without building a DOM tree. Used as a safe fallback when HTML exceeds limits.
pub fn html_to_plain_text(html: &str, max_chars: usize) -> String {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut out = String::new();
    let mut chars = 0usize;
    let mut last_space = true;

    while i < len && chars < max_chars {
        if bytes[i] == b'<' {
            i += 1;
            if i >= len {
                break;
            }
            if bytes[i..].starts_with(b"!--") {
                i = skip_until_seq(bytes, i + 3, b"-->");
                continue;
            }
            let is_end = bytes[i] == b'/';
            if is_end {
                i += 1;
            }
            let start = i;
            while i < len && is_tag_char(bytes[i]) {
                i += 1;
            }
            let tag = TagName::from_bytes(&bytes[start..i]);
            let (next_i, _) = scan_tag_end(bytes, i, false).unwrap_or((bytes.len(), false));
            i = next_i;
            let name = tag.as_bytes();
            if !is_end && matches!(name, b"style" | b"script") {
                i = skip_raw_text_element(bytes, i, name);
            } else if is_block_break_tag(name) && !out.ends_with('\n') && !out.is_empty() {
                out.push('\n');
                chars += 1;
                last_space = true;
            }
            continue;
        }
        let next_tag = bytes[i..]
            .iter()
            .position(|&b| b == b'<')
            .map_or(len, |rel| i + rel);
        let chunk = &html[i..next_tag];
        for ch in chunk.chars() {
            if chars >= max_chars {
                break;
            }
            if ch.is_whitespace() {
                if !last_space {
                    out.push(' ');
                    chars += 1;
                    last_space = true;
                }
            } else {
                out.push(ch);
                chars += 1;
                last_space = false;
            }
        }
        i = next_tag;
    }

    out.trim().to_owned()
}

fn is_tag_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b':' || b == b'_'
}

fn skip_until_seq(bytes: &[u8], start: usize, needle: &[u8]) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    bytes[start..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map_or(bytes.len(), |pos| start + pos + needle.len())
}

/// Past the comment whose text starts at `start` (just after `<!--`),
/// ending it where the HTML tokenizer does: `<!-->` and `<!--->` are
/// whole comments, and `--!>` closes one as `-->` does.
fn skip_comment(bytes: &[u8], start: usize) -> usize {
    let rest = &bytes[start.min(bytes.len())..];
    if rest.starts_with(b">") {
        return start + 1;
    }
    if rest.starts_with(b"->") {
        return start + 2;
    }
    let mut i = start;
    while i < bytes.len() {
        let Some(rel) = bytes[i..].iter().position(|&b| b == b'-') else {
            return bytes.len();
        };
        i += rel;
        let tail = &bytes[i..];
        if tail.starts_with(b"-->") {
            return i + 3;
        }
        if tail.starts_with(b"--!>") {
            return i + 4;
        }
        i += 1;
    }
    bytes.len()
}

/// Whether the innermost open SVG or MathML root is not under an HTML
/// integration point opened after it, so the parser builds foreign
/// elements there.
fn in_foreign_content(stack: &[TagName]) -> bool {
    let root = stack
        .iter()
        .rposition(|tag| matches!(tag.as_bytes(), b"svg" | b"math"));
    let integration = stack.iter().rposition(|tag| {
        matches!(
            tag.as_bytes(),
            b"foreignobject"
                | b"desc"
                | b"title"
                | b"annotation-xml"
                | b"mi"
                | b"mo"
                | b"mn"
                | b"ms"
                | b"mtext"
        )
    });
    match (root, integration) {
        (Some(root), Some(point)) => root > point,
        (Some(_), None) => true,
        _ => false,
    }
}

/// An HTML start tag inside SVG or MathML closes the foreign elements, as
/// the parser does, so what follows is HTML again.
fn leave_foreign_content(stack: &mut Vec<TagName>) {
    while in_foreign_content(stack) {
        let Some(root) = stack
            .iter()
            .rposition(|tag| matches!(tag.as_bytes(), b"svg" | b"math"))
        else {
            return;
        };
        stack.truncate(root);
    }
}

/// HTML start tags that break out of foreign content.
fn is_breakout_element(name: &[u8]) -> bool {
    matches!(
        name,
        b"b" | b"big"
            | b"blockquote"
            | b"body"
            | b"br"
            | b"center"
            | b"code"
            | b"dd"
            | b"div"
            | b"dl"
            | b"dt"
            | b"em"
            | b"embed"
            | b"h1"
            | b"h2"
            | b"h3"
            | b"h4"
            | b"h5"
            | b"h6"
            | b"head"
            | b"hr"
            | b"i"
            | b"img"
            | b"li"
            | b"listing"
            | b"menu"
            | b"meta"
            | b"nobr"
            | b"ol"
            | b"p"
            | b"pre"
            | b"ruby"
            | b"s"
            | b"small"
            | b"span"
            | b"strong"
            | b"strike"
            | b"sub"
            | b"sup"
            | b"table"
            | b"tt"
            | b"u"
            | b"ul"
            | b"var"
            | b"font"
    )
}

/// Rejects CSS (a stylesheet or a `style` attribute) nested deeper than
/// [`MAX_CSS_NESTING`], counting blocks and functions as the CSS tokenizer
/// reads them: brackets in strings, comments and escapes nest nothing.
/// `litehtml`'s parser caps nesting itself; this refuses such CSS early.
fn check_css_nesting(css: &[u8]) -> Result<(), HtmlLimitError> {
    let len = css.len();
    let mut depth = 0usize;
    let mut i = 0;
    while i < len {
        match css[i] {
            b'\\' => i += 1,
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < len && css[i] != quote && css[i] != b'\n' {
                    if css[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            },
            b'/' if css.get(i + 1) == Some(&b'*') => {
                i = css[i + 2..]
                    .windows(2)
                    .position(|pair| pair == b"*/")
                    .map_or(len, |pos| i + 2 + pos + 1);
            },
            b'(' | b'[' | b'{' => {
                depth += 1;
                if depth > MAX_CSS_NESTING {
                    return Err(HtmlLimitError::CssNesting {
                        depth,
                        limit: MAX_CSS_NESTING,
                    });
                }
            },
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {},
        }
        i += 1;
    }
    Ok(())
}

fn skip_to_gt(bytes: &[u8], start: usize) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    bytes[start..]
        .iter()
        .position(|&b| b == b'>')
        .map_or(bytes.len(), |pos| start + pos + 1)
}

/// Past the end of the start tag whose name ends at `i`, read as the HTML
/// tokenizer reads it, and whether it ends `/>`: a quote opens a value only
/// right after an attribute name's `=`, and any other `>` ends the tag.
/// With `check_style`, a `style` attribute's value is checked as CSS on
/// the way.
fn scan_tag_end(
    bytes: &[u8],
    mut i: usize,
    check_style: bool,
) -> Result<(usize, bool), HtmlLimitError> {
    #[derive(PartialEq)]
    enum State {
        BeforeName,
        Name,
        AfterName,
    }
    let len = bytes.len();
    let mut state = State::BeforeName;
    // Where the last attribute name starts and ends.
    let mut name = (i, i);
    while i < len {
        let b = bytes[i];
        i += 1;
        match b {
            b'>' => return Ok((i, false)),
            b'/' => {
                if bytes.get(i) == Some(&b'>') {
                    return Ok((i + 1, true));
                }
                state = State::BeforeName;
            },
            b'=' if state != State::BeforeName => {
                while i < len && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                let value = match bytes.get(i) {
                    Some(&quote @ (b'"' | b'\'')) => {
                        let start = i + 1;
                        let end = bytes[start..]
                            .iter()
                            .position(|&c| c == quote)
                            .map_or(len, |rel| start + rel);
                        i = (end + 1).min(len);
                        start..end
                    },
                    _ => {
                        let start = i;
                        while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                            i += 1;
                        }
                        start..i
                    },
                };
                if check_style && bytes[name.0..name.1].eq_ignore_ascii_case(b"style") {
                    check_css_nesting(&bytes[value])?;
                }
                if i >= len {
                    return Ok((len, false));
                }
                state = State::BeforeName;
            },
            _ if b.is_ascii_whitespace() => {
                if state == State::Name {
                    state = State::AfterName;
                }
            },
            // A name's first character may be `=`, a quote or anything else.
            _ => {
                if state != State::Name {
                    name.0 = i - 1;
                }
                name.1 = i;
                state = State::Name;
            },
        }
    }
    Ok((len, false))
}

/// Every start tag the tokenizer reads begins at a `<` followed by a letter,
/// in whatever state it is: an upper bound on start tags that no reading of
/// the markup can get round. The parser adds implied elements and clones of
/// formatting elements beyond them; gumbo's own node budget bounds those.
fn check_start_tags(bytes: &[u8]) -> Result<(), HtmlLimitError> {
    let count = bytes
        .windows(2)
        .filter(|pair| pair[0] == b'<' && pair[1].is_ascii_alphabetic())
        .count();
    if count > MAX_START_TAGS {
        return Err(HtmlLimitError::Elements {
            count,
            limit: MAX_START_TAGS,
        });
    }
    Ok(())
}

fn skip_raw_text_element(bytes: &[u8], mut i: usize, name: &[u8]) -> usize {
    while i < bytes.len() {
        let Some(rel) = bytes[i..].iter().position(|&b| b == b'<') else {
            return bytes.len();
        };
        i += rel + 1;
        if i < bytes.len() && bytes[i] == b'/' {
            let start = i + 1;
            let end = start + name.len();
            if end <= bytes.len()
                && bytes[start..end].eq_ignore_ascii_case(name)
                && (end == bytes.len() || !is_tag_char(bytes[end]))
            {
                return skip_to_gt(bytes, end);
            }
        }
    }
    bytes.len()
}

fn is_void_element(name: &[u8]) -> bool {
    matches!(
        name,
        b"area"
            | b"base"
            | b"br"
            | b"col"
            | b"embed"
            | b"hr"
            | b"img"
            | b"input"
            | b"link"
            | b"meta"
            | b"param"
            | b"source"
            | b"track"
            | b"wbr"
    )
}

fn is_block_break_tag(name: &[u8]) -> bool {
    matches!(
        name,
        b"br"
            | b"p"
            | b"div"
            | b"tr"
            | b"li"
            | b"h1"
            | b"h2"
            | b"h3"
            | b"h4"
            | b"h5"
            | b"h6"
            | b"blockquote"
            | b"pre"
            | b"hr"
    )
}

fn auto_close_optional(stack: &mut Vec<TagName>, opening: &[u8]) {
    let pop_if = |stack: &mut Vec<TagName>, pred: fn(&[u8]) -> bool| {
        if stack.last().is_some_and(|t| pred(t.as_bytes())) {
            stack.pop();
        }
    };
    match opening {
        b"p" | b"div" | b"table" | b"ul" | b"ol" | b"blockquote" | b"pre" | b"h1" | b"h2"
        | b"h3" | b"h4" | b"h5" | b"h6" | b"header" | b"footer" | b"section" | b"article"
        | b"aside" | b"nav" => pop_if(stack, |t| t == b"p"),
        b"li" => pop_if(stack, |t| t == b"li"),
        b"dt" | b"dd" => pop_if(stack, |t| matches!(t, b"dt" | b"dd")),
        b"td" | b"th" => pop_if(stack, |t| matches!(t, b"td" | b"th")),
        b"tr" => {
            while stack
                .last()
                .is_some_and(|t| matches!(t.as_bytes(), b"td" | b"th" | b"tr"))
            {
                stack.pop();
            }
        },
        b"thead" | b"tbody" | b"tfoot" => {
            while stack.last().is_some_and(|t| {
                matches!(
                    t.as_bytes(),
                    b"td" | b"th" | b"tr" | b"thead" | b"tbody" | b"tfoot"
                )
            }) {
                stack.pop();
            }
        },
        b"option" => pop_if(stack, |t| t == b"option"),
        _ => {},
    }
}
