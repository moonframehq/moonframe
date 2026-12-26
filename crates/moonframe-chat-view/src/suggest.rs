//! The next messages an agent suggests, each on a hidden line of its reply:
//!
//! ```text
//! The map has your three stops.
//! ::next Add places to eat on the way
//! ```
//!
//! The first is the likeliest. Lines in a code fence are the agent's words.
//!
//! The rules are Sheprd's (`sheprd_chat_protocol::next_step`), which the
//! pinned protocol predates: once the pin has them, use those.

use {
    herdr_chat_protocol::{Author, EntryKind, Status, Transcript},
    serde::Serialize,
    std::borrow::Cow,
};

const MARK: &str = "::next";
/// The most suggestions a reply offers; later ones are dropped.
const MAX_STEPS: usize = 3;
/// The most characters of one; a longer one is dropped, not cut.
const MAX_CHARS: usize = 200;

/// What a chat offers to send next, likeliest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Suggestions {
    /// The key of the answer they came with, which putting them away is
    /// remembered by.
    pub entry: String,
    pub steps: Vec<String>,
}

/// The suggestions of the last answer, while the chat waits for a prompt:
/// nothing runs, is queued or asks, and nobody wrote since.
pub fn suggestions(transcript: &Transcript) -> Option<Suggestions> {
    if transcript.status != Status::Idle
        || transcript.turn.is_some()
        || transcript.read_only
        || !transcript.permissions.is_empty()
        || !transcript.queued.is_empty()
    {
        return None;
    }
    for entry in transcript.entries.iter().rev() {
        match &entry.kind {
            EntryKind::Agent { text } => {
                let steps = steps(text);
                return (!steps.is_empty()).then(|| Suggestions {
                    entry: crate::rows::key(entry),
                    steps,
                });
            },
            // An agent that took over has not said anything yet.
            EntryKind::User { .. }
            | EntryKind::Handoff(_)
            | EntryKind::Image {
                author: Author::User,
                ..
            } => return None,
            _ => {},
        }
    }
    None
}

/// `text`, an answer, without its suggestions. While it streams, neither
/// does the beginning of one show.
pub fn without(text: &str, streaming: bool) -> Cow<'_, str> {
    let last = text.rsplit('\n').next().unwrap_or_default().trim_start();
    let begun = streaming && !last.is_empty() && last != MARK && MARK.starts_with(last);
    if !begun && !text.contains(MARK) {
        return Cow::Borrowed(text);
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut hid = false;
    for (line, step) in lines(text) {
        if step.is_some() {
            hid = true;
        } else {
            kept.push(line);
        }
    }
    if begun && !fenced(text) {
        kept.pop();
        hid = true;
    }
    if hid {
        Cow::Owned(kept.join("\n").trim_end().to_owned())
    } else {
        Cow::Borrowed(text)
    }
}

/// Whether [`without`] leaves anything of `text`, mostly read off its first
/// line: a long chat asks this of each answer it does not show.
pub(crate) fn speaks(text: &str, streaming: bool) -> bool {
    let first = text.split('\n').next().unwrap_or_default();
    if !streaming && !first.trim().is_empty() && !first.contains(MARK) {
        return true;
    }
    !without(text, streaming).is_empty()
}

fn steps(text: &str) -> Vec<String> {
    let mut steps: Vec<String> = Vec::new();
    if !text.contains(MARK) {
        return steps;
    }
    for step in lines(text).filter_map(|(_, step)| step) {
        let fits = (1..=MAX_CHARS).contains(&step.chars().count());
        if fits && steps.len() < MAX_STEPS && !steps.iter().any(|other| other == step) {
            steps.push(step.to_owned());
        }
    }
    steps
}

/// Each line of `text`, with what it suggests when it is a `::next` line
/// outside code: empty for a bare one, which is hidden all the same.
fn lines(text: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
    let mut fence = None;
    text.split('\n').map(move |line| {
        let step = match step_fence(&mut fence, line) {
            true => None,
            false => step(line),
        };
        (line, step)
    })
}

fn step(line: &str) -> Option<&str> {
    let rest = indented(line)?.trim_end().strip_prefix(MARK)?;
    (rest.is_empty() || rest.starts_with([' ', '\t'])).then(|| rest.trim())
}

/// `line` without its indent, when that is not one of a code block.
fn indented(line: &str) -> Option<&str> {
    let text = line.trim_start_matches(' ');
    (line.len() - text.len() <= 3).then_some(text)
}

/// Whether `text` ends inside a code fence.
fn fenced(text: &str) -> bool {
    let mut fence = None;
    for line in text.split('\n') {
        step_fence(&mut fence, line);
    }
    fence.is_some()
}

/// Follows code fences over `line`, true when it is part of one. `fence` is
/// the open one's character and length.
fn step_fence(fence: &mut Option<(char, usize)>, line: &str) -> bool {
    let text = indented(line).unwrap_or_default();
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'));
    let run = mark.map_or(0, |mark| text.chars().take_while(|c| *c == mark).count());
    let rest = &text[run..];
    match (*fence, mark) {
        (Some((open, length)), _) => {
            if mark == Some(open) && run >= length && rest.trim().is_empty() {
                *fence = None;
            }
            true
        },
        // An inline span may start a line; a fence's info has no backtick.
        (None, Some(mark)) if run >= 3 && !(mark == '`' && rest.contains('`')) => {
            *fence = Some((mark, run));
            true
        },
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
