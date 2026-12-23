//! What the user typed, out of what their agent was sent, and files read only
//! in part: a session's log can be hundreds of megabytes.

use {
    serde_json::Value,
    std::{
        fs::File,
        io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom},
        path::Path,
    },
};

/// How much of a log's start and end is read.
const HEAD: u64 = 1 << 20;
const TAIL: u64 = 256 << 10;
/// The most characters of a title or a reply.
const SHOWN: usize = 120;

/// The JSON lines from the start of the file at `path`, up to [`HEAD`] of it,
/// read only as far as they are asked for.
pub(crate) fn begins(path: &Path) -> io::Result<impl Iterator<Item = Value> + use<>> {
    let file = BufReader::new(open(path)?.take(HEAD));
    Ok(file
        .split(b'\n')
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_slice(&line).ok()))
}

/// The start of the file at `path`, up to [`HEAD`] of it.
pub(crate) fn head(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open(path)?.take(HEAD).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The end of the file at `path`, which may begin within a line.
pub(crate) fn tail(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = open(path)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL)))?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn open(path: &Path) -> io::Result<File> {
    // Opening a pipe would wait for its writer.
    if !std::fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    File::open(path)
}

/// Each line of `bytes` that is whole JSON, from the first.
pub(crate) fn lines(bytes: &[u8]) -> impl DoubleEndedIterator<Item = Value> + '_ {
    bytes
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
}

/// The text of a message's `content`: a string, or parts with a `text`.
pub(crate) fn content(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The first line the user typed in a prompt. Apps and agents put notes of
/// their own before it, in tags (`<environment_context>…`), and Codex the
/// project's AGENTS.md; a prompt of nothing else is not the user's.
pub(crate) fn typed(prompt: &str) -> Option<String> {
    let mut rest = prompt.trim_start();
    while let Some(after) = rest.strip_prefix('<') {
        let name: &str = after
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .next()
            .unwrap_or_default();
        if name.is_empty() {
            break;
        }
        // Without its end, the note was cut and hides where the user began.
        let end = format!("</{name}>");
        let at = rest.find(&end)?;
        rest = rest[at + end.len()..].trim_start();
    }
    if rest.starts_with("# AGENTS.md instructions") {
        return None;
    }
    shown(rest)
}

/// The first line of `text` with words in it, cut to what a row shows.
pub(crate) fn shown(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let line = line.trim_start_matches(['#', '*', '>', ' ']).trim();
    let line = line.replace("**", "");
    if line.is_empty() {
        return None;
    }
    let mut cut: String = line.chars().take(SHOWN).collect();
    if cut.len() < line.len() {
        cut.push('…');
    }
    Some(cut)
}
