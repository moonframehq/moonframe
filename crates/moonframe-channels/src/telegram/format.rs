//! An agent's Markdown as Telegram shows it, in messages it takes.

/// The longest piece, in the UTF-16 units Telegram counts: it takes 4096, and
/// a fence closed at the end adds a little.
const MOST: usize = 3800;

/// One message, formatted, and as written where Telegram refuses that.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub(super) html: String,
    pub(super) plain: String,
}

pub(super) fn pieces(text: &str) -> Vec<Piece> {
    split(text)
        .into_iter()
        .map(|plain| Piece {
            html: html(&plain),
            plain,
        })
        .collect()
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_fence(line: &str) -> bool {
    line.trim_start().starts_with("```")
}

/// `text` between lines where it can, code that goes on fenced in each piece.
fn split(text: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let mut size = 0;
    let mut fenced = false;
    for line in text.trim().lines().flat_map(short) {
        let long = units(line) + 1;
        if size + long > MOST && !piece.trim().is_empty() {
            if fenced {
                piece.push_str("```");
            }
            pieces.push(piece.trim_end().to_owned());
            piece = if fenced {
                "```\n".to_owned()
            } else {
                String::new()
            };
            size = piece.len();
        }
        fenced ^= is_fence(line);
        piece.push_str(line);
        piece.push('\n');
        size += long;
    }
    if !piece.trim().is_empty() {
        pieces.push(piece.trim_end().to_owned());
    }
    pieces
}

/// A line in parts that fit.
fn short(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut from, mut size) = (0, 0);
    for (at, letter) in line.char_indices() {
        if size + letter.len_utf16() > MOST - 16 {
            parts.push(&line[from..at]);
            (from, size) = (at, 0);
        }
        size += letter.len_utf16();
    }
    parts.push(&line[from..]);
    parts
}

fn html(text: &str) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if is_fence(line) {
            out.push_str(if fenced {
                "</pre>\n"
            } else {
                "<pre>"
            });
            fenced = !fenced;
            continue;
        }
        let title = line.trim_start_matches('#');
        let level = line.len() - title.len();
        if fenced {
            escape(line, &mut out);
        } else if (1..=6).contains(&level) && title.starts_with(' ') {
            out.push_str("<b>");
            escape(&title.trim().replace("**", ""), &mut out);
            out.push_str("</b>");
        } else {
            inline(line, &mut out);
        }
        out.push('\n');
    }
    if fenced {
        out.push_str("</pre>");
    }
    out.trim_end().to_owned()
}

fn escape(text: &str, out: &mut String) {
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            letter => out.push(letter),
        }
    }
}

/// What is between `mark` at the start of `text` and the next one, and the
/// rest.
fn between<'a>(text: &'a str, mark: &str) -> Option<(&'a str, &'a str)> {
    let (inner, rest) = text.strip_prefix(mark)?.split_once(mark)?;
    (!inner.trim().is_empty()).then_some((inner, rest))
}

/// `[words](https://…)` at the start of `text`, and the rest.
fn link(text: &str) -> Option<(&str, &str, &str)> {
    let (words, rest) = text.strip_prefix('[')?.split_once("](")?;
    let (address, rest) = rest.split_once(')')?;
    let web = address.starts_with("https://") || address.starts_with("http://");
    (web && !words.contains('[') && !address.contains(char::is_whitespace))
        .then_some((words, address, rest))
}

fn inline(mut text: &str, out: &mut String) {
    while let Some(letter) = text.chars().next() {
        if let Some((code, rest)) = between(text, "`") {
            out.push_str("<code>");
            escape(code, out);
            out.push_str("</code>");
            text = rest;
        } else if let Some((bold, rest)) = between(text, "**") {
            out.push_str("<b>");
            // No bold is left in it, so this ends.
            inline(bold, out);
            out.push_str("</b>");
            text = rest;
        } else if let Some((words, address, rest)) = link(text) {
            // Its address shows too: the words may say another.
            escape(words, out);
            out.push_str(" (");
            escape(address, out);
            out.push(')');
            text = rest;
        } else {
            let (one, rest) = text.split_at(letter.len_utf8());
            escape(one, out);
            text = rest;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_shows_and_nothing_in_it_is_markup() {
        assert_eq!(
            html("## Next\n**Two** of `a<b>` & c"),
            "<b>Next</b>\n<b>Two</b> of <code>a&lt;b&gt;</code> &amp; c"
        );
        assert_eq!(
            html("```sh\nls <x>\n```\ndone"),
            "<pre>ls &lt;x&gt;\n</pre>\ndone"
        );
        assert_eq!(
            html("<a href=\"x\">2 ** 3"),
            "&lt;a href=&quot;x&quot;&gt;2 ** 3"
        );
        assert_eq!(
            html("[the bank](https://example.com/a)"),
            "the bank (https://example.com/a)"
        );
        assert_eq!(html("#5 is open, `half"), "#5 is open, `half");
    }

    #[test]
    fn a_long_answer_is_cut_between_lines_with_its_code_fenced() {
        let code: String = (0..400).map(|at| format!("line number {at}\n")).collect();
        let pieces = split(&format!("Look:\n```\n{code}```\nThat is all."));
        assert!(pieces.len() > 1);
        for piece in &pieces {
            assert!(units(piece) <= 4096, "{}", units(piece));
            assert_eq!(piece.matches("```").count() % 2, 0);
        }
        let all: String = pieces.concat();
        assert!((0..400).all(|at| all.contains(&format!("line number {at}"))));
        assert!(split("  \n ").is_empty());
    }

    #[test]
    fn a_line_with_no_end_is_cut_too_and_none_of_it_lost() {
        let line = "😀".repeat(5000);
        let pieces = split(&line);
        assert!(pieces.iter().all(|piece| units(piece) <= 4096));
        assert_eq!(pieces.concat(), line);
    }
}
