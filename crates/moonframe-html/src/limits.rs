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

/// Reason an HTML document was rejected by [`check_html_limits`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HtmlLimitError {
    Bytes { bytes: usize, limit: usize },
    Depth { depth: usize, limit: usize },
    Elements { count: usize, limit: usize },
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
                    i += 3;
                    i = skip_until_seq(bytes, i, b"-->");
                } else if bytes[i..].starts_with(b"![CDATA[") {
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
                let (next_i, self_closing) = scan_tag_end(bytes, i);
                i = next_i;

                element_count += 1;
                if element_count > MAX_ELEMENT_COUNT {
                    return Err(HtmlLimitError::Elements {
                        count: element_count,
                        limit: MAX_ELEMENT_COUNT,
                    });
                }

                let name = tag.as_bytes();
                if self_closing || is_void_element(name) {
                    continue;
                }

                auto_close_optional(&mut stack, name);

                if matches!(name, b"style" | b"script") {
                    if stack.len() + 1 > MAX_ELEMENT_DEPTH {
                        return Err(HtmlLimitError::Depth {
                            depth: stack.len() + 1,
                            limit: MAX_ELEMENT_DEPTH,
                        });
                    }
                    i = skip_raw_text_element(bytes, i, name);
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
            let (next_i, _) = scan_tag_end(bytes, i);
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

fn skip_to_gt(bytes: &[u8], start: usize) -> usize {
    if start >= bytes.len() {
        return bytes.len();
    }
    bytes[start..]
        .iter()
        .position(|&b| b == b'>')
        .map_or(bytes.len(), |pos| start + pos + 1)
}

fn scan_tag_end(bytes: &[u8], mut i: usize) -> (usize, bool) {
    let mut quote: u8 = 0;
    let mut last_non_ws: u8 = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = b;
                last_non_ws = b;
            },
            b'>' => return (i, last_non_ws == b'/'),
            _ if !b.is_ascii_whitespace() => {
                last_non_ws = b;
            },
            _ => {},
        }
    }
    (bytes.len(), false)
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
