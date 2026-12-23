//! Cutting text to a size, and writing durations and token counts.

use std::borrow::Cow;

/// `text` with each MCP tool in it as a person reads it: agents name one
/// `mcp__maps__find_place`, which is `maps: find place`.
pub(crate) fn called(text: &str) -> Cow<'_, str> {
    const MARK: &str = "mcp__";
    // A command, in backticks, stays as it runs.
    if !text.contains(MARK) || text.contains('`') {
        return Cow::Borrowed(text);
    }
    let words = text.split(' ').map(|word| {
        let name = word
            .strip_prefix(MARK)
            .and_then(|name| name.split_once("__"))
            .filter(|(server, tool)| {
                let plain = |part: &str| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
                };
                plain(server) && plain(tool)
            });
        match name {
            Some((server, tool)) => Cow::Owned(format!("{server}: {}", tool.replace('_', " "))),
            None => Cow::Borrowed(word),
        }
    });
    Cow::Owned(words.collect::<Vec<_>>().join(" "))
}

/// `text`'s first `max` bytes, ending with `…` when cut.
pub(crate) fn head(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut at = max;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    format!("{}…", &text[..at])
}

/// `text`'s last `max` bytes, starting with `…` when cut.
pub(crate) fn tail(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut at = text.len() - max;
    while !text.is_char_boundary(at) {
        at += 1;
    }
    format!("…{}", &text[at..])
}

/// The last `lines` lines of `text` that say something, at most `max`
/// bytes; `None` when nothing is left.
pub(crate) fn last_lines(text: &str, lines: usize, max: usize) -> Option<String> {
    if lines == 0 || max == 0 {
        return None;
    }
    let kept: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    let from = kept.len().saturating_sub(lines);
    let shown = kept[from..].join("\n");
    (!shown.is_empty()).then(|| tail(&shown, max))
}

/// The first line of `text` that says something, at most `max` bytes.
pub(crate) fn first_line(text: &str, max: usize) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| head(line, max))
}

/// `text`, Markdown, as one plain paragraph of at most `max` bytes: its
/// lines joined, without code blocks, the marks of headings, quotes, lists
/// and emphasis, or links' addresses; `None` when nothing is left. It reads
/// only as far as the paragraph needs.
pub(crate) fn plain(text: &str, max: usize) -> Option<String> {
    let mut words = String::new();
    let mut code = false;
    for line in text.lines() {
        if words.len() > max {
            break;
        }
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            code = !code;
            continue;
        }
        let line = unmarked(line);
        if code || line.is_empty() {
            continue;
        }
        if !words.is_empty() {
            words.push(' ');
        }
        inline(line, &mut words, max);
    }
    let words = words.trim_end();
    (!words.is_empty()).then(|| head(words, max))
}

/// `line` without the heading, quote or list mark it starts with.
fn unmarked(line: &str) -> &str {
    let mut line = line;
    loop {
        // A mark is one only before a space: `#tag` and `3.14` stay.
        let marked = |rest: &'_ str| rest.is_empty() || rest.starts_with(' ');
        let hashes = line.trim_start_matches('#');
        let rest = if marked(hashes) {
            hashes
        } else {
            line
        };
        let rest = rest.trim_start_matches('>');
        let rest = ["- ", "* ", "+ "]
            .iter()
            .find_map(|mark| rest.strip_prefix(mark))
            .unwrap_or(rest);
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let after = rest.get(digits + 1..).unwrap_or("");
        let numbered = digits > 0 && matches!(rest[digits..].chars().next(), Some('.' | ')'));
        let rest = if numbered && marked(after) {
            after
        } else {
            rest
        };
        let rest = rest.trim_start();
        if rest.len() == line.len() {
            return rest;
        }
        line = rest;
    }
}

/// Writes `line` to `out` without emphasis, code marks or link addresses,
/// stopping once `out` is past `max` bytes.
fn inline(line: &str, out: &mut String, max: usize) {
    let mut rest = line;
    let mut before = ' ';
    while let Some(c) = rest.chars().next() {
        if out.len() > max {
            return;
        }
        let after = &rest[c.len_utf8()..];
        rest = after;
        match c {
            // Only Markdown's escapes: `C:\new` keeps its backslash.
            '\\' => match after.chars().next() {
                Some(escaped) if escaped.is_ascii_punctuation() => {
                    out.push(escaped);
                    rest = &after[1..];
                },
                _ => out.push(c),
            },
            '`' | '*' => {},
            '~' if after.starts_with('~') => rest = &after[1..],
            // A word's own underscore stays: snake_case.
            '_' if !(before.is_alphanumeric()
                && after.chars().next().is_some_and(char::is_alphanumeric)) => {},
            '!' if after.starts_with('[') => {},
            '[' => match link(after) {
                Some((label, next)) => {
                    inline(label, out, max);
                    rest = next;
                },
                None => out.push(c),
            },
            _ => out.push(c),
        }
        before = c;
    }
}

/// A link's label and what follows it, for `after` just past its `[`.
fn link(after: &str) -> Option<(&str, &str)> {
    let close = after.find("](")?;
    let label = &after[..close];
    if label.contains('[') {
        return None;
    }
    let address = &after[close + 2..];
    // An address may hold parentheses of its own: (a_(b)).
    let mut depth = 0_usize;
    let end = address.char_indices().find_map(|(at, c)| match c {
        '(' => {
            depth += 1;
            None
        },
        ')' if depth == 0 => Some(at),
        ')' => {
            depth -= 1;
            None
        },
        _ => None,
    })?;
    Some((label, &address[end + 1..]))
}

/// A duration as a person reads it: `850ms`, `12s`, `3m 05s`, `1h 02m`.
pub fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0 => format!("{ms}ms"),
        1..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// A token count, short: `950`, `12.4k`, `1.2M`.
pub fn tokens(count: u64) -> String {
    match count {
        0..1000 => count.to_string(),
        1000..1_000_000 => short(count, 1000, "k"),
        _ => short(count, 1_000_000, "M"),
    }
}

fn short(count: u64, unit: u64, suffix: &str) -> String {
    let tenths = count.saturating_mul(10) / unit;
    if tenths >= 1000 || tenths.is_multiple_of(10) {
        format!("{}{suffix}", tenths / 10)
    } else {
        format!("{}.{}{suffix}", tenths / 10, tenths % 10)
    }
}
