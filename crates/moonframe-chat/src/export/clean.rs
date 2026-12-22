//! What an export hides: the user's name in paths to their home folder, and
//! what looks like a key. Only keys that say what they are by how they begin
//! can be told apart; a password reads like any word.

use std::path::Path;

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

pub(super) fn text(text: &str, home: Option<&Path>) -> String {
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

/// `text` without the insides of private key files, whole or cut short.
fn blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("-----BEGIN ") {
        let line = at + "-----BEGIN ".len();
        // What it holds, to the end of its first line's dashes.
        let Some((kind, _)) = rest[line..].split_once("-----") else {
            break;
        };
        let (before, after) = rest.split_at(line + kind.len() + "-----".len());
        out.push_str(before);
        rest = after;
        if kind.contains("PRIVATE KEY") {
            out.push_str(HIDDEN);
            rest = &after[inside(after)..];
        }
    }
    out + rest
}

/// How far a key's insides may go in `text`: to its last line, or to a quote,
/// which ends the text it is in where that is JSON or code. A key cut short
/// takes the words after it too, rather than leave any of itself.
fn inside(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'"' | b'\'' | b'`' | b'<' => break,
            b'-' if text[at..].starts_with("-----") => break,
            // A line's end in JSON; any other escape may be a quote.
            b'\\' if matches!(bytes.get(at + 1), Some(b'n' | b'r' | b't')) => at += 2,
            b'\\' => break,
            _ => at += 1,
        }
    }
    at
}
