//! What an export hides: the user's name in paths to their home folder, and
//! what looks like a key. Only keys that say what they are by how they begin
//! can be told apart; a password reads like any word.
//!
//! Each text is cleaned by itself, before it is put in a page or in JSON: a
//! key cut short is hidden to its text's end, which takes nothing else along.

use {serde_json::Value, std::path::Path};

/// How keys begin that services give out.
const KEYS: &[&str] = &[
    // keep-sorted start
    "AIza",
    "AKIA",
    "gho_",
    "ghp_",
    "ghs_",
    "ghu_",
    "github_pat_",
    "glpat-",
    "sk-ant-",
    "sk-proj-",
    "sk_live_",
    "xoxb-",
    "xoxp-",
    // keep-sorted end
];
/// The shortest rest of a key: fewer letters are someone writing about one.
const MIN_KEY: usize = 12;

const HIDDEN: &str = "[hidden]";
/// The edges of a key's file, before what it is.
const BEGIN: &str = "-----BEGIN ";
const END: &str = "-----END ";
/// The longest name of what such a file is.
const MAX_LABEL: usize = 64;

/// Notes put in what is said by Claude's own program and by Sheprd's: the
/// user's setup and what it recalls of other projects, not the conversation.
const NOTES: [(&str, &str); 2] = [
    ("<system-reminder>", "</system-reminder>"),
    ("<sheprd ", "</sheprd>"),
];

/// Cleans every text in `value`, names of fields too, without its notes.
pub(crate) fn value(value: &mut Value, home: Option<&Path>) {
    let clean = |found: &str| text(&without_notes(found), home);
    match value {
        Value::String(found) => *found = clean(found),
        Value::Array(items) => {
            for item in items {
                self::value(item, home);
            }
        },
        Value::Object(fields) => {
            *fields = std::mem::take(fields)
                .into_iter()
                .map(|(name, mut field)| {
                    self::value(&mut field, home);
                    (clean(&name), field)
                })
                .collect();
        },
        _ => {},
    }
}

/// `text` without the programs' notes; one with no end goes to the end.
pub(crate) fn without_notes(text: &str) -> String {
    let mut text = text.to_owned();
    for (open, close) in NOTES {
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some((before, note)) = rest.split_once(open) {
            out.push_str(before);
            rest = note.split_once(close).map_or("", |(_, after)| after);
        }
        text = out + rest;
    }
    text
}

pub(crate) fn text(text: &str, home: Option<&Path>) -> String {
    let mut out = blocks(text);
    for start in KEYS {
        out = keys(&out, start);
    }
    match home.and_then(Path::to_str).filter(|home| home.len() > 1) {
        Some(home) => homes(&out, home),
        None => out,
    }
}

/// `text` with `~` for the folder `home`, not for one whose name goes on.
fn homes(text: &str, home: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(home) {
        let (before, found) = rest.split_at(at);
        let after = &found[home.len()..];
        out.push_str(before);
        let whole = !after.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-');
        out.push_str(if whole {
            "~"
        } else {
            home
        });
        rest = after;
    }
    out + rest
}

/// `text` without what follows `start` as a key would.
fn keys(text: &str, start: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(start) {
        let (before, after) = rest.split_at(at + start.len());
        out.push_str(before);
        let long = after
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            .count();
        if long >= MIN_KEY {
            out.push_str(HIDDEN);
            rest = &after[long..];
        } else {
            rest = after;
        }
    }
    out + rest
}

/// `text` without the insides of private key files. One cut short is hidden
/// to the end of the text, or from its start where only its end is there.
fn blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let begin = edge(rest, BEGIN);
        let end = edge(rest, END);
        match (begin, end) {
            (Some((_, inside)), Some((last, after))) if inside <= last => {
                out.push_str(&rest[..inside]);
                out.push_str(HIDDEN);
                out.push_str(&rest[last..after]);
                rest = &rest[after..];
            },
            // Its start was cut: what is before its end may be the key.
            (_, Some((last, after))) => {
                out.push_str(HIDDEN);
                out.push_str(&rest[last..after]);
                rest = &rest[after..];
            },
            (Some((_, inside)), None) => {
                out.push_str(&rest[..inside]);
                out.push_str(HIDDEN);
                return out;
            },
            (None, None) => return out + rest,
        }
    }
}

/// Where the first line of a private key that starts with `mark` is in
/// `text`, and where it ends.
fn edge(text: &str, mark: &str) -> Option<(usize, usize)> {
    text.match_indices(mark).find_map(|(at, _)| {
        let label = &text[at + mark.len()..];
        let long = label
            .bytes()
            .take(MAX_LABEL)
            .take_while(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || *byte == b' ')
            .count();
        let whole = label[..long].contains("PRIVATE KEY") && label[long..].starts_with("-----");
        whole.then(|| (at, at + mark.len() + long + "-----".len()))
    })
}
