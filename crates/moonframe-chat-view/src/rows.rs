//! The transcript's entries as rows: a run of tool calls (with the thoughts
//! between them) becomes one group, a sub-agent's steps count in its call,
//! and a prompt loses its context frame and its file lines.

use {
    crate::{
        Limits,
        auto::{Sender, told},
        poke::poked,
        suggest, text, tool, unframe,
    },
    herdr_chat_protocol::{
        ATTACHED, Activity, ActivityKind, ActivityState, Agent, Author, Entry, EntryId, EntryKind,
        Guest, HandedOver, NoticeLevel, Tool, ToolKind, ToolStatus, Transcript, TurnEnd,
    },
    plan::{Piece, Plan, Steps},
    serde::Serialize,
};

mod plan;

/// One row of the conversation. Each has a `key`, the same for as long as
/// the row lives, to keep its fold and to scroll to.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Row {
    /// What the user said.
    User {
        key: String,
        text: String,
        /// The names of the files it carried.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        /// It went with an app's context frame, which is not shown.
        context: bool,
        /// Who wrote it, when the user allowed a guest's prompt rather
        /// than typing it: `Bob via tma`.
        #[serde(skip_serializing_if = "Option::is_none")]
        guest: Option<String>,
        /// Auto sent it, not the user.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        auto: bool,
        /// The plugin that woke the chat with it, for another agent.
        #[serde(skip_serializing_if = "Option::is_none")]
        poke: Option<String>,
    },
    /// The agent's answer, Markdown.
    Answer {
        key: String,
        text: String,
        /// Still being written.
        streaming: bool,
    },
    /// The agent's reasoning, shown folded under its first line.
    Thought {
        key: String,
        text: String,
        gist: String,
        streaming: bool,
    },
    /// A run of tool calls.
    Tools(ToolGroup),
    /// A picture in the conversation; its bytes are not carried.
    Image {
        key: String,
        /// `"user"` or `"agent"`.
        author: &'static str,
    },
    /// Something the program says about the session.
    Notice {
        key: String,
        /// `"info" "warning" "error"`.
        level: &'static str,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        details: Option<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        answers: Vec<QuestionView>,
    },
    /// Another agent took the conversation over.
    Handoff {
        key: String,
        /// The agents' names, such as `codex`; `from` is none for a chat
        /// that had none before.
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<&'static str>,
        to: &'static str,
        /// Entries handed over, and ones left out for length.
        kept: usize,
        omitted: usize,
        /// It went back to its own earlier session.
        resumed: bool,
        /// `Continued in Codex: 12 entries handed over`.
        text: String,
    },
    /// A command the user ran themselves, without the agent: not in the
    /// transcript, so whoever ran it puts its row among the others.
    Shell {
        key: String,
        command: String,
        /// What it printed, or the end of that.
        output: String,
        /// `"running" "done" "failed"`.
        state: &'static str,
        /// Why it failed: `exit 2`.
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// How a turn ended.
    Turn {
        key: String,
        /// `"done" "cancelled" "limit" "refused" "failed" "other"`.
        end: &'static str,
        duration_ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        tokens: Option<u64>,
        /// `Worked 1m 12s · 12.4k tokens`.
        text: String,
    },
}

impl Row {
    pub fn key(&self) -> &str {
        match self {
            Self::User { key, .. }
            | Self::Answer { key, .. }
            | Self::Thought { key, .. }
            | Self::Image { key, .. }
            | Self::Notice { key, .. }
            | Self::Handoff { key, .. }
            | Self::Shell { key, .. }
            | Self::Turn { key, .. } => key,
            Self::Tools(group) => &group.key,
        }
    }
}

/// A run of tool calls between the agent's words, folded to one line.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolGroup {
    pub key: String,
    /// `Read 3 files, ran 2 commands`, or the one call's own title.
    pub title: String,
    /// `"running"` while any call runs, otherwise the last call’s
    /// outcome (`"done"`, `"stopped"` or `"failed"`).
    pub status: &'static str,
    /// The turn is working on it now: nothing came after it yet. A view
    /// shows it open while it is live and folds it once it is not.
    pub live: bool,
    /// Its calls, counting stopped children separately from failures.
    pub count: usize,
    pub failed: usize,
    #[serde(skip_serializing_if = "crate::is_zero")]
    pub stopped: usize,
    /// The title of the call running now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// Files it changed, with their line counts, totalled per file.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileChange>,
    /// Items before the first one kept.
    pub more: usize,
    pub items: Vec<ToolItem>,
    /// The diagrams its `moonframe mcp diagrams` calls showed, each once
    /// in the order they came: kept whole, as `items` may drop them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub diagrams: Vec<DiagramRef>,
}

/// A diagram a call showed: its id, and the run its answer named, which
/// tells it from another session's diagram of the same id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DiagramRef {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
}

/// A call in a group, or a thought between calls.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum ToolItem {
    Tool(ToolView),
    Thought {
        key: String,
        gist: String,
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolView {
    /// Transcript entry used to retrieve the original text on demand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_key: Option<String>,
    /// The agent's id for the call.
    pub id: String,
    /// `"read" "edit" "delete" "move" "search" "execute" "think" "fetch"
    /// "switch_mode" "subagent" "other"`.
    pub kind: &'static str,
    pub title: String,
    /// `"pending" "running" "done" "failed" "stopped"`.
    pub status: &'static str,
    /// The end of its output, or a sub-agent's running step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileChange>,
    /// Calls a sub-agent made under it.
    pub steps: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileChange {
    pub path: String,
    /// Lines added and removed, when herdr carried both sides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<u64>,
    /// A file the call wrote anew.
    pub new: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct QuestionView {
    pub question: String,
    pub answer: String,
}

/// The last `limits.rows` rows of a transcript, oldest first.
pub(crate) struct Kept {
    pub rows: Vec<Row>,
    /// The rows before them.
    pub hidden: usize,
    /// One line for a list of chats: the last thing said or done, whether
    /// or not its row is kept.
    pub last: Option<String>,
}

/// The last rows of `transcript`. Only those are built: the ones before are
/// counted, so a long chat costs what it shows. The first one kept moves a
/// quarter of `limits.rows` at a time, not with each new row, so what a view
/// has of the rows before (see [`page`]) stays next to it for a while.
pub(crate) fn kept(transcript: &Transcript, working: bool, limits: &Limits) -> Kept {
    let plan = Plan::new(&transcript.entries, working);
    let step = (limits.rows / 4).max(1);
    let over = plan.pieces.len().saturating_sub(limits.rows);
    let hidden = over.next_multiple_of(step).min(plan.pieces.len());
    let (before, shown) = plan.pieces.split_at(hidden);
    let build = |piece: &Piece| piece_row(&plan, piece, &transcript.activities, limits);
    let rows: Vec<Row> = shown.iter().map(build).collect();
    let last = rows
        .iter()
        .rev()
        .find_map(line)
        .or_else(|| before.iter().rev().find_map(|piece| line(&build(piece))));
    Kept { rows, hidden, last }
}

/// Rows older than those a view has, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Page {
    pub rows: Vec<Row>,
    /// Whether `entries` had rows before these.
    pub more: bool,
}

/// The last rows of `entries` before the one named `before`, at most
/// `limits.rows`; none when that is not among them, nor any before it. With
/// `cut`, `entries` begin somewhere in a conversation, so a group they begin
/// with may lack its start: it is left for the page before, unless it is all
/// there is.
pub fn page(entries: &[Entry], before: EntryId, cut: bool, limits: &Limits) -> Page {
    Page::with_activities(entries, &[], before, cut, limits)
}

impl Page {
    /// Like [`page`], with the activity reports still available for these calls.
    pub fn with_activities(
        entries: &[Entry],
        activities: &[Activity],
        before: EntryId,
        cut: bool,
        limits: &Limits,
    ) -> Self {
        let plan = Plan::new(entries, false);
        let older = |piece: &Piece| plan.first(piece).is_some_and(|id| id < before);
        let end = plan.pieces.partition_point(older);
        let partial = cut && end > 1 && matches!(plan.pieces.first(), Some(Piece::Group { .. }));
        let start = end.saturating_sub(limits.rows).max(usize::from(partial));
        Page {
            rows: plan.pieces[start..end]
                .iter()
                .map(|piece| piece_row(&plan, piece, activities, limits))
                .collect(),
            more: start > 0,
        }
    }
}

/// The row `piece` stands for.
fn piece_row(plan: &Plan, piece: &Piece, activities: &[Activity], limits: &Limits) -> Row {
    match piece {
        Piece::Entry { entry, streaming } => row(key(entry), &entry.kind, *streaming, limits),
        Piece::Group { entries, live } => {
            let entries: Vec<&Entry> = plan.run(entries).collect();
            Row::Tools(group(&entries, &plan.steps, activities, *live, limits))
        },
    }
}

pub(crate) fn key(entry: &Entry) -> String {
    format!("e{}", entry.id.0)
}

/// A row for an entry that is not a tool call.
fn row(key: String, kind: &EntryKind, streaming: bool, limits: &Limits) -> Row {
    match kind {
        EntryKind::User {
            text, files, guest, ..
        } => user(key, text, *files, guest.as_ref(), limits),
        EntryKind::Handoff(handed) => handoff(key, handed),
        EntryKind::Agent { text } => Row::Answer {
            key,
            text: text::tail(&suggest::without(text, streaming), limits.answer),
            streaming,
        },
        EntryKind::Image { author, .. } => Row::Image {
            key,
            author: match author {
                Author::User => "user",
                Author::Agent => "agent",
            },
        },
        EntryKind::Notice {
            answers,
            details,
            level,
            text,
        } => Row::Notice {
            key,
            level: match level {
                NoticeLevel::Info => "info",
                NoticeLevel::Warning => "warning",
                NoticeLevel::Error => "error",
            },
            text: text::head(text, limits.text),
            details: details
                .as_deref()
                .map(|details| text::head(details, limits.text)),
            answers: answers
                .iter()
                .take(32)
                .map(|answer| QuestionView {
                    question: text::head(&answer.question, limits.text.min(2048)),
                    answer: text::head(&answer.answer, limits.text.min(2048)),
                })
                .collect(),
        },
        EntryKind::Turn(summary) => {
            let end = match summary.end {
                TurnEnd::Done => "done",
                TurnEnd::Cancelled => "cancelled",
                TurnEnd::Limit => "limit",
                TurnEnd::Refused => "refused",
                TurnEnd::Failed => "failed",
                TurnEnd::Other => "other",
            };
            let took = text::duration(summary.duration_ms);
            let mut line = match summary.end {
                TurnEnd::Done | TurnEnd::Other => format!("Worked {took}"),
                TurnEnd::Cancelled => format!("Stopped after {took}"),
                TurnEnd::Limit => format!("Reached its limit after {took}"),
                TurnEnd::Refused => format!("Refused after {took}"),
                TurnEnd::Failed => format!("Failed after {took}"),
            };
            let tokens = summary
                .tokens
                .map(|tokens| tokens.total)
                .filter(|total| *total > 0);
            if let Some(total) = tokens {
                line.push_str(&format!(" · {} tokens", text::tokens(total)));
            }
            Row::Turn {
                key,
                end,
                duration_ms: summary.duration_ms,
                tokens,
                text: line,
            }
        },
        EntryKind::Thought { text } => Row::Thought {
            key,
            gist: gist(text),
            text: text::tail(text, limits.answer),
            streaming,
        },
        // Tool calls go through `group`.
        EntryKind::Tool(_) => Row::Answer {
            key,
            text: String::new(),
            streaming,
        },
    }
}

/// The divider where another agent took over.
fn handoff(key: String, handed: &HandedOver) -> Row {
    let to = handed.to.display_name();
    let mut text = if handed.resumed {
        format!("Back to {to}")
    } else {
        format!("Continued in {to}")
    };
    match (handed.kept, handed.omitted) {
        (0, _) => {},
        (1, 0) => text.push_str(": 1 entry handed over"),
        (kept, 0) => text.push_str(&format!(": {kept} entries handed over")),
        (kept, omitted) => {
            text.push_str(&format!(": {kept} entries handed over, {omitted} left out"));
        },
    }
    Row::Handoff {
        key,
        from: handed.from.map(Agent::wire_name),
        to: handed.to.wire_name(),
        kept: handed.kept,
        omitted: handed.omitted,
        resumed: handed.resumed,
        text,
    }
}

/// A guest as a row names them: `Bob via tma`.
pub(crate) fn guest_name(guest: &Guest) -> String {
    format!(
        "{} via {}",
        text::head(&guest.name, 100),
        text::head(&guest.tool, 100)
    )
}

/// A prompt as its bubble shows it: no context frame, no file lines.
fn user(key: String, text: &str, files: usize, guest: Option<&Guest>, limits: &Limits) -> Row {
    let (context, prompt) = if guest.is_none() {
        unframe(text)
    } else {
        (None, text)
    };
    let (words, names) = said_with_files(prompt, files);
    Row::User {
        key,
        text: text::head(&words, limits.text),
        files: names,
        context: context.is_some(),
        guest: guest.map(guest_name),
        auto: guest.is_none() && told(text).0 == Some(Sender::Auto),
        poke: guest
            .is_none()
            .then(|| poked(text).0.map(|by| text::head(by, 100)))
            .flatten(),
    }
}

/// What the user said in `prompt`, and the names of the `files` its last
/// lines say went with it.
pub fn said_with_files(prompt: &str, files: usize) -> (String, Vec<String>) {
    let mut lines: Vec<&str> = prompt.split('\n').collect();
    let mut names = Vec::new();
    for _ in 0..files {
        match lines.last().and_then(|line| line.strip_prefix(ATTACHED)) {
            Some(name) => names.push(text::head(name, 512)),
            None => break,
        }
        lines.pop();
    }
    names.reverse();
    (lines.join("\n").trim_end().to_owned(), names)
}

/// ACP also uses Failed for cancelled calls. Only a matching sub-agent
/// report distinguishes a deliberate stop from failure.
fn stopped_child(tool: &Tool, activities: &[Activity]) -> bool {
    tool.status == ToolStatus::Failed
        && tool.kind == ToolKind::Subagent
        && activities.iter().any(|activity| {
            activity.call_id == tool.call_id
                && activity.kind == ActivityKind::Subagent
                && activity.state == ActivityState::Killed
        })
}

/// A run of tool calls, with the thoughts between them, as one group. Its
/// counts and files are the whole run's; only its last items are built.
fn group(
    entries: &[&Entry],
    steps: &Steps,
    activities: &[Activity],
    live: bool,
    limits: &Limits,
) -> ToolGroup {
    let tools: Vec<&Tool> = entries
        .iter()
        .filter_map(|entry| match &entry.kind {
            EntryKind::Tool(tool) => Some(tool),
            _ => None,
        })
        .collect();
    let more = entries.len().saturating_sub(limits.group);
    let mut files = Vec::new();
    let mut items = Vec::with_capacity(entries.len() - more);
    let mut failed = 0;
    let mut stopped = 0;
    let mut running = None;
    let mut last = "done";
    for (index, entry) in entries.iter().enumerate() {
        match &entry.kind {
            EntryKind::Tool(tool) => {
                if tool::running(tool.status) {
                    running = Some(tool);
                }
                last = if stopped_child(tool, activities) {
                    stopped += 1;
                    "stopped"
                } else {
                    failed += usize::from(tool.status == ToolStatus::Failed);
                    tool::status_name(tool.status)
                };
                let changed = tool::files(tool, limits);
                add_files(&mut files, &changed);
                if index >= more {
                    let steps = steps.get(tool.call_id.as_str());
                    let steps = steps.map_or(&[][..], Vec::as_slice);
                    let mut view = tool::view(tool, steps, changed, limits, key(entry));
                    view.status = last;
                    items.push(ToolItem::Tool(view));
                }
            },
            EntryKind::Thought { text } if index >= more => items.push(ToolItem::Thought {
                key: key(entry),
                gist: gist(text),
                text: text::tail(text, limits.text),
            }),
            // A run has nothing else.
            _ => {},
        }
    }
    files.truncate(50);
    let status = if running.is_some() {
        "running"
    } else {
        last
    };
    let current = running.and_then(|tool| text::first_line(&text::called(&tool.title), 300));
    let mut diagrams: Vec<DiagramRef> = Vec::new();
    for tool in &tools {
        shown_diagrams(tool, steps, 0, &mut diagrams);
    }
    ToolGroup {
        key: entries.first().map(|first| key(first)).unwrap_or_default(),
        title: tool::group_title(&tools, limits),
        status,
        live,
        count: tools.len(),
        failed,
        stopped,
        current,
        files,
        more,
        items,
        diagrams,
    }
}

/// Adds the diagrams `tool` showed to `out`, each once, and those its
/// sub-agent's steps showed (their own steps too, a few levels down): a
/// step is no row, so its group draws its diagram.
fn shown_diagrams(tool: &Tool, steps: &Steps, depth: usize, out: &mut Vec<DiagramRef>) {
    if let Some(shown) = tool::diagram(tool)
        && !out.contains(&shown)
    {
        out.push(shown);
    }
    if depth >= 4 {
        return;
    }
    for step in steps.get(tool.call_id.as_str()).into_iter().flatten() {
        shown_diagrams(step, steps, depth + 1, out);
    }
}

/// Adds the files a call `changed` to its group's, each once, its counts
/// summed.
fn add_files(files: &mut Vec<FileChange>, changed: &[FileChange]) {
    for change in changed {
        match files.iter_mut().find(|file| file.path == change.path) {
            Some(file) => {
                file.added = file.added.zip(change.added).map(|(a, b)| a + b);
                file.removed = file.removed.zip(change.removed).map(|(a, b)| a + b);
            },
            None => files.push(change.clone()),
        }
    }
}

/// A thought's first line, without the Markdown emphasis agents put on it.
fn gist(text: &str) -> String {
    text::first_line(text, 200)
        .map(|line| {
            line.replace("**", "")
                .replace("__", "")
                .trim_matches(|c| c == '#' || c == ' ')
                .to_owned()
        })
        .unwrap_or_default()
}

/// What a list of chats says of `row`; `None` for one that says nothing.
fn line(row: &Row) -> Option<String> {
    match row {
        Row::Answer { text, .. } => said_line(false, text),
        Row::Tools(group) => Some(group.current.clone().unwrap_or_else(|| group.title.clone())),
        Row::User { text, .. } => said_line(true, text),
        _ => None,
    }
}

/// The line a list of chats shows of a message: the user's first, or the last
/// of the agent's.
pub fn said_line(user: bool, text: &str) -> Option<String> {
    if user {
        return text::first_line(text, 200);
    }
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| text::head(line, 200))
}

/// The opening of an answer, as [`reply`] has it.
pub fn said_opening(text: &str) -> Option<String> {
    text::plain(text, 300)
}

/// The opening of the agent's last answer, as plain text for a list of
/// chats; `None` before it has answered, or when that answer is only code.
pub(crate) fn reply(transcript: &Transcript) -> Option<String> {
    let running = transcript.status != herdr_chat_protocol::Status::Idle;
    let text = transcript
        .entries
        .iter()
        .rev()
        .find_map(|entry| match &entry.kind {
            EntryKind::Agent { text } => {
                Some(suggest::without(text, running)).filter(|text| !text.trim().is_empty())
            },
            _ => None,
        })?;
    said_opening(&text)
}
