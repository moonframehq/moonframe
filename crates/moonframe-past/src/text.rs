//! What the user typed, out of what their agent was sent, and files read only
//! in part: a session's log can be hundreds of megabytes.

use {
    crate::apps::Look,
    serde::de::DeserializeOwned,
    serde_json::Value,
    std::{
        fs::File,
        io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom},
        path::Path,
        sync::atomic::Ordering,
    },
};

/// How much of a log's start and end is read.
const HEAD: u64 = 1 << 20;
const TAIL: u64 = 256 << 10;
/// How much of a whole log is read at a time.
const READ: usize = 256 << 10;
/// The most characters of a title or a reply.
const SHOWN: usize = 120;

/// The JSON lines from the start of the file at `path`, up to [`HEAD`] of it,
/// read only as far as they are asked for.
pub(crate) fn begins(path: &Path) -> io::Result<impl Iterator<Item = Value> + use<>> {
    heads(path)
}

/// As [`begins`], each line that is a `T` read as one: what `T` leaves out,
/// such as what was said, is passed over.
pub(crate) fn heads<T: DeserializeOwned>(
    path: &Path,
) -> io::Result<impl Iterator<Item = T> + use<T>> {
    let file = BufReader::new(open(path)?.take(HEAD));
    Ok(file
        .split(b'\n')
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_slice(&line).ok()))
}

/// The file at `path` from its start, for one that is a single value.
pub(crate) fn whole(path: &Path) -> io::Result<BufReader<File>> {
    open(path).map(BufReader::new)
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
pub fn content(content: &Value) -> String {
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

/// Calls `tell` with each line of the file at `path` that is JSON, and has one
/// of `look.lines` if there are some, until it answers false. The others are
/// not parsed: most of a log is what tools answered.
pub(crate) fn each(path: &Path, look: &Look, mut tell: impl FnMut(&Value) -> bool) {
    let Ok(file) = open(path) else {
        return;
    };
    let mut file = BufReader::with_capacity(READ, file);
    let mut line = Vec::new();
    while !look.stopped.load(Ordering::Relaxed) {
        line.clear();
        if !file.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
            return;
        }
        let skipped = look
            .lines
            .as_ref()
            .is_some_and(|words| !words.is_match(&line));
        if !skipped
            && let Ok(value) = serde_json::from_slice(&line)
            && !tell(&value)
        {
            return;
        }
    }
}

/// The first line the user typed in a prompt.
pub fn typed(prompt: &str) -> Option<String> {
    shown(own(prompt)?)
}

/// What the user typed in a prompt. Apps and agents put notes of
/// their own before it, in tags (`<environment_context>…`), and Codex the
/// project's AGENTS.md; a prompt of nothing else is not the user's.
pub(crate) fn own(prompt: &str) -> Option<&str> {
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
    Some(rest.trim_end())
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
