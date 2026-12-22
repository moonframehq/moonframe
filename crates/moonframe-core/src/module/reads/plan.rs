//! A deliberately small subset of already compiled Luau. Accept only a
//! standalone view with direct dotted reads. No rewriting, no inference
//! about called functions, and no alias that could carry the lens away.

use super::FieldsRead;

const MAX_PATHS: usize = 16;
const MAX_DEPTH: usize = 6;
const MAX_NAME: usize = 64;

pub(super) fn analyze(source: &str) -> Option<FieldsRead> {
    if source.len() > 8192 || !source.contains("app") {
        return None;
    }
    let words = tokens(source)?;
    let [
        "return",
        "mod",
        "{",
        "view",
        "=",
        "function",
        "(",
        state,
        ",",
        "app",
        ")",
        body @ ..,
    ] = words.as_slice()
    else {
        return None;
    };
    if !identifier(state) || *state == "app" {
        return None;
    }
    let body = body.strip_suffix(&["}"])?;
    let body = body
        .strip_suffix(&[","])
        .unwrap_or(body)
        .strip_suffix(&["end"])?;
    let mut reads = FieldsRead::default();
    let mut count = 0;
    let mut alias = None;
    for (i, &word) in body.iter().enumerate() {
        // A second function could capture the lens or replace the view.
        // Allow early returns, but never a second definition after the view.
        if matches!(word, "function" | "while" | "for" | "repeat" | "do")
            || (word == "end" && !matches!(body.get(i + 1), Some(&("local" | "return"))))
        {
            return None;
        }
        // A write might succeed on an eager table and fail on a proxy.
        if word == "=" && !matches!(&body[..i], [.., "local", _]) {
            return None;
        }
        // Field names after a dot are never variable references. This
        // includes the second "feed" in local feed = app.feed.
        if body[..i].last() == Some(&".") {
            continue;
        }
        let (key, mut tail) = if word == "app" {
            let [".", key, rest @ ..] = &body[i + 1..] else {
                return None;
            };
            if !identifier(key) {
                return None;
            }
            // One direct binding, e.g. local git = app.git; return ...
            if let [.., "local", name, "="] = &body[..i]
                && matches!(rest.first(), Some(&("local" | "return" | "if" | ";")))
            {
                if alias.is_some() || !identifier(name) || *name == "app" || name == state {
                    return None;
                }
                alias = Some((*name, *key));
                continue;
            }
            (*key, rest)
        } else if let Some((name, key)) = alias
            && name == word
        {
            (key, &body[i + 1..])
        } else {
            continue;
        };
        // A truthiness guard like app.git and app.git.branch. A successful
        // leaf comparison already requires both roots to be maps.
        if matches!(tail.first(), Some(&("and" | "then")))
            && matches!(&body[..i], [
                ..,
                "if" | "elseif" | "not" | "and" | "or" | "(" | "return" | "="
            ])
        {
            continue;
        }
        let mut path = Vec::new();
        while let [".", field, rest @ ..] = tail {
            if !identifier(field) || path.len() == MAX_DEPTH {
                return None;
            }
            path.push((*field).to_owned());
            tail = rest;
        }
        count += 1;
        if path.is_empty() || count > MAX_PATHS {
            return None;
        }
        reads
            .keys
            .entry(key.to_owned())
            .or_default()
            .paths
            .push(path);
    }
    Some(reads)
}

fn identifier(word: &str) -> bool {
    word.len() <= MAX_NAME
        && word
            .as_bytes()
            .first()
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
}

// Only ordinary strings and line comments. Reject ambiguous lexical forms
// (long brackets, interpolation, escapes) instead of trying to skip them.
fn tokens(mut source: &str) -> Option<Vec<&str>> {
    let mut words = Vec::new();
    while let Some(&first) = source.as_bytes().first() {
        let n = match first {
            b' ' | b'\t' | b'\r' | b'\n' => {
                source = &source[1..];
                continue;
            },
            b'-' if source.starts_with("--") => {
                if source.starts_with("--[") {
                    return None;
                }
                let (comment, rest) = source.split_once('\n').unwrap_or((source, ""));
                if comment.trim_end_matches('\r').contains('\r') {
                    return None;
                }
                source = rest;
                continue;
            },
            b'\'' | b'"' => {
                let end = source[1..].find(first as char)? + 1;
                if source[1..end].contains(['\\', '\n', '\r']) {
                    return None;
                }
                end + 1
            },
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'0'..=b'9' => source
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                .count(),
            b'.' if source.starts_with("..") => 2,
            b'=' | b'<' | b'>' | b'~' if source.as_bytes().get(1) == Some(&b'=') => 2,
            b'(' | b')' | b'{' | b'}' | b',' | b';' | b'.' | b'=' | b'~' | b'+' | b'-' | b'*'
            | b'/' | b'<' | b'>' | b'#' => 1,
            _ => return None,
        };
        let (word, rest) = source.split_at(n);
        words.push(word);
        source = rest;
    }
    Some(words)
}
