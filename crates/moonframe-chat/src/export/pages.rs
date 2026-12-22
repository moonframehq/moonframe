//! A chat as a page to read: what was said in order, and under each tool
//! what it ran and what came back.

use {
    herdr_chat_protocol::{EntryKind, Tool, ToolContent, Transcript},
    std::fmt::Write as _,
};

pub(super) fn chat(transcript: &Transcript) -> String {
    let mut out = String::new();
    if transcript.truncated {
        out.push_str("(It is longer: the start is left out.)\n\n");
    }
    for entry in &transcript.entries {
        match &entry.kind {
            EntryKind::User { text, .. } => {
                let (_, said) = moonframe_chat_view::unframe(text);
                let _ = write!(out, "## User\n\n{said}\n\n");
            },
            EntryKind::Agent { text } => {
                let _ = write!(out, "## {}\n\n{text}\n\n", transcript.agent);
            },
            EntryKind::Thought { text } => {
                let _ = write!(out, "### Thought\n\n{}\n\n", fenced(text, ""));
            },
            EntryKind::Image { image, .. } => {
                let _ = write!(out, "![A picture]({})\n\n", image.data);
            },
            EntryKind::Tool(tool) => self::tool(&mut out, tool),
            EntryKind::Turn(turn) => {
                let end = name(&turn.end);
                let _ = write!(
                    out,
                    "_Turn ended: {end}, {} s_\n\n",
                    turn.duration_ms / 1000
                );
            },
            EntryKind::Notice { text, details, .. } => {
                let _ = write!(out, "_{text}_\n\n");
                if let Some(details) = details {
                    let _ = write!(out, "{}\n\n", fenced(details, ""));
                }
            },
            EntryKind::Handoff(_) => out.push_str("_Another agent took over._\n\n"),
        }
    }
    for asked in &transcript.permissions {
        let _ = write!(out, "_Waiting for the user: {}_\n\n", asked.title);
    }
    out
}

/// What the app put before the first prompt, where the transcript has it.
pub(super) fn brief(transcript: &Transcript) -> Option<String> {
    transcript
        .entries
        .iter()
        .find_map(|entry| match &entry.kind {
            EntryKind::User { text, .. } => moonframe_chat_view::unframe(text).0.map(str::to_owned),
            _ => None,
        })
}

fn tool(out: &mut String, tool: &Tool) {
    let _ = write!(
        out,
        "### Tool: {}\n\n{}, {}\n\n",
        tool.title,
        name(&tool.kind),
        name(&tool.status)
    );
    for part in &tool.content {
        let shown = match part {
            ToolContent::Text { text } => fenced(text, ""),
            ToolContent::Diff { path, old, new } => {
                let mut diff = format!("{path}\n");
                for (mark, side) in [('-', old.as_deref()), ('+', Some(new))] {
                    for line in side.into_iter().flat_map(str::lines) {
                        let _ = writeln!(diff, "{mark}{line}");
                    }
                }
                fenced(diff.trim_end(), "diff")
            },
            ToolContent::Image { image } => format!("![A picture]({})", image.data),
            ToolContent::Terminal { id } => format!("(terminal {id})"),
        };
        let _ = write!(out, "{shown}\n\n");
    }
}

/// A protocol's name for `value`, as it is sent.
fn name(value: &impl serde::Serialize) -> String {
    let name = serde_json::to_value(value).unwrap_or_default();
    name.as_str().unwrap_or("other").replace('_', " ")
}

/// `text` in a code fence longer than any it has.
fn fenced(text: &str, language: &str) -> String {
    let longest = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{language}\n{text}\n{fence}")
}
