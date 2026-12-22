//! Text as a voice should read it: code, tables and chat markup left out,
//! Markdown marks and links replaced by their words.

/// What a web address reads as.
pub const LINK_WORDS: &str = "a link";

/// `text` as a voice should read it, with web addresses read as "a link".
pub fn speakable(text: &str) -> String {
    speakable_in(text, &mut false, LINK_WORDS)
}

/// [`speakable`], with web addresses read as `link` ("the link in the
/// chat").
pub fn speakable_with(text: &str, link: &str) -> String {
    speakable_in(text, &mut false, link)
}

/// `text` without fenced code blocks (```` ``` ```` to ```` ``` ````); one
/// left open runs to the end.
pub fn remove_code_fences(text: &str) -> String {
    let mut in_code = false;
    let kept: Vec<&str> = text
        .split('\n')
        .filter(|line| {
            if line.trim_start().starts_with("```") {
                in_code = !in_code;
                return false;
            }
            !in_code
        })
        .collect();
    kept.join("\n")
}

/// `text` without Markdown pipe tables: runs of two or more table-like lines
/// holding a separator row (`|---|---|`). Pipes that are not a table stay.
pub fn remove_tables(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut kept = Vec::with_capacity(lines.len());
    let mut index = 0;
    while index < lines.len() {
        let end = table_end(&lines, index);
        if end > index {
            index = end;
        } else {
            kept.push(lines[index]);
            index += 1;
        }
    }
    kept.join("\n")
}

/// Where the table starting at `start` ends, or `start` when none does.
fn table_end(lines: &[&str], start: usize) -> usize {
    let mut end = start;
    while end < lines.len() && is_table_line(lines[end]) {
        end += 1;
    }
    let block = &lines[start..end];
    if block.len() >= 2 && block.iter().any(|row| is_table_separator(row)) {
        end
    } else {
        start
    }
}

/// Whether `line` could be a row of a Markdown table: a pipe, or a
/// separator. Only a run holding a separator is a table.
fn is_table_line(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty() && (trimmed.contains('|') || is_table_separator(trimmed))
}

/// Whether `line` is a table's separator row (`|---|:--:|` or `---+---`).
pub(crate) fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim();
    let dashes = |cell: &str| {
        let cell = cell.trim();
        !cell.is_empty() && cell.chars().all(|c| c == '-' || c == ':')
    };
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    (!inner.is_empty() && inner.contains('-') && inner.split('|').all(dashes))
        || (trimmed.contains('+')
            && trimmed.contains('-')
            && trimmed.trim_matches('+').split('+').all(dashes))
}

/// The label of an action button line, `::button[Label](url)`.
fn button_label(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix("::button[")?;
    let end = rest.find(']')?;
    rest[end + 1..]
        .starts_with('(')
        .then(|| rest[..end].trim())
        .filter(|label| !label.is_empty())
}

/// `speakable` for a piece of a longer text: `in_code` says whether the
/// text before it left a code block open, and is left as this one does.
pub(crate) fn speakable_in(text: &str, in_code: &mut bool, link: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let raw = lines[index];
        let mut line = raw.trim();
        if line.starts_with("```") {
            *in_code = !*in_code;
            index += 1;
            continue;
        }
        if *in_code {
            index += 1;
            continue;
        }
        let end = table_end(&lines, index);
        if end > index {
            index = end;
            continue;
        }
        index += 1;
        if let Some(label) = button_label(raw) {
            kept.push(label);
            continue;
        }
        // Markup blocks (:::modal, ::wizz, ::next) are for the screen.
        if line.starts_with("::") {
            continue;
        }
        line = line.trim_start_matches(['#', '>']).trim();
        for marker in ["- ", "* ", "+ "] {
            line = line.strip_prefix(marker).unwrap_or(line);
        }
        if let Some(dot) = line.find('.')
            && dot > 0
            && line[..dot].bytes().all(|byte| byte.is_ascii_digit())
            && line[dot + 1..].starts_with(' ')
        {
            line = &line[dot + 2..];
        }
        if !line.is_empty() {
            kept.push(line);
        }
    }
    let mut spoken = links(&kept.join(" "));
    spoken = markup(&spoken);
    spoken = urls(&spoken, link);
    for mark in ["**", "__", "`", "~~"] {
        spoken = spoken.replace(mark, "");
    }
    spoken = emphasis(&spoken);
    spoken.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `[words](target)` and `![words](target)` as their words.
fn links(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let open = if chars[at] == '!' && chars.get(at + 1) == Some(&'[') {
            at + 1
        } else {
            at
        };
        if chars[open] == '['
            && let Some(close) = find(&chars, open + 1, ']', &[])
            && chars.get(close + 1) == Some(&'(')
            && let Some(end) = find(&chars, close + 2, ')', &[])
        {
            out.extend(&chars[open + 1..close]);
            at = end + 1;
            continue;
        }
        out.push(chars[at]);
        at += 1;
    }
    out
}

/// `:name[words]`, such as `:big[pass]`, as its words.
fn markup(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        if chars[at] == ':' {
            let name = chars[at + 1..]
                .iter()
                .take_while(|c| c.is_ascii_lowercase())
                .count();
            let open = at + 1 + name;
            if name > 0
                && chars.get(open) == Some(&'[')
                && let Some(close) = find(&chars, open + 1, ']', &[])
            {
                out.extend(&chars[open + 1..close]);
                at = close + 1;
                continue;
            }
        }
        out.push(chars[at]);
        at += 1;
    }
    out
}

/// Web addresses as `link`.
fn urls(text: &str, link: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| rest.find(scheme))
        .min()
    {
        out.push_str(&rest[..start]);
        out.push_str(link);
        let tail = &rest[start..];
        let end = tail.find(char::is_whitespace).unwrap_or(tail.len());
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// `*words*` and `_words_` as their words, when they open after a space and
/// close before one or punctuation: `snake_case` stays.
fn emphasis(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let mark = chars[at];
        let opens = matches!(mark, '*' | '_') && (at == 0 || chars[at - 1].is_whitespace());
        if opens
            && let Some(close) = find(&chars, at + 1, mark, &['*', '_'])
            && close > at + 1
            && chars
                .get(close + 1)
                .is_none_or(|next| next.is_whitespace() || matches!(next, '.' | ',' | '!' | '?'))
        {
            out.extend(&chars[at + 1..close]);
            at = close + 1;
            continue;
        }
        out.push(mark);
        at += 1;
    }
    out
}

/// The first `wanted` from `from`, unless a `stop`, a newline or a second
/// opening bracket comes first.
fn find(chars: &[char], from: usize, wanted: char, stop: &[char]) -> Option<usize> {
    for (offset, c) in chars.get(from..)?.iter().enumerate() {
        if *c == wanted {
            return Some(from + offset);
        }
        if stop.contains(c) || *c == '\n' || (wanted == ']' && *c == '[') {
            return None;
        }
    }
    None
}
