//! What a chat view draws, prepared from herdr's chat [`Transcript`]: no
//! GUI, no framework, only data a view walks top to bottom.
//!
//! - **Rows**, in order: the user's prompts (an app's context frame left
//!   out of the bubble, the files they carried as names), the agent's
//!   answers and thoughts, runs of tool calls folded into one group with a
//!   one-line title and status, pictures, notices, and each turn's summary
//!   (how long it took, the tokens it used). A sub-agent's own steps count
//!   in its call rather than showing as rows.
//! - **What the user may send next**: the messages the agent suggests in
//!   its last answer, whose lines are left out of it.
//! - **What waits on the user**: permission questions with the agent's
//!   options, and the prompts queued behind the running turn.
//! - **The session's controls**: the mode, model and effort pickers with
//!   their choices, any other setting, auto-accept, usage, the plan, the
//!   running sub-agents and shells, and the slash commands to complete.
//! - **The session around it**: the agents it may hand over to, the pull
//!   requests its agent worked on, and how many others watch.
//!
//! Everything is bounded by [`Limits`], so a long session prepares into
//! what a view can hold. A prompt an app framed with [`frame`] shows
//! without its frame; [`unframe`] reads one back.

// keep-sorted start
pub mod auto;
mod clock;
mod controls;
pub mod poke;
mod rows;
pub mod scheduled;
mod session;
mod subagents;
mod suggest;
mod text;
mod tool;
// keep-sorted end

use {
    herdr_chat_protocol::{EntryKind, Status, Transcript},
    serde::Serialize,
};

pub use {
    clock::{clock, ticking},
    controls::{
        ActivityView, ChoiceView, CommandView, Controls, PermissionChoice, PermissionView, Picker,
        PlanItem, PlanView, QuestionAsked, QuestionChoice, QueuedView, UsageView, controls,
        never_asks,
    },
    rows::{
        DiagramRef, FileChange, Page, QuestionView, Row, ToolGroup, ToolItem, ToolView, page,
        said_line, said_opening, said_with_files,
    },
    session::{AgentChoice, PullRequestView, agent_id, agent_label},
    subagents::{
        StepView, SubagentSteps, SubagentView, steps as subagent_steps, stop as stop_subagents,
    },
    suggest::{Suggestions, suggestions, without as without_suggestions},
    text::{duration, tokens},
};

/// Opens the context frame an app puts before a prompt.
pub const CONTEXT_OPEN: &str = "<app-context>\n";
/// Closes it; the user's own prompt follows.
pub const CONTEXT_CLOSE: &str = "\n</app-context>\n\n";

/// `prompt` with `context` before it, in a frame [`unframe`] (and so the
/// view) recognizes: the agent reads both, the user's bubble shows only
/// the prompt. An empty context frames nothing.
pub fn frame(context: &str, prompt: &str) -> String {
    let context = context.trim();
    if context.is_empty() {
        return prompt.to_owned();
    }
    format!("{CONTEXT_OPEN}{context}{CONTEXT_CLOSE}{prompt}")
}

/// A prompt's context frame and the prompt after it; no frame, no context.
/// What [`auto`] and [`poke`] put before them is left out. Pokes never carry
/// an app context frame, so `<app-context>` inside a poke body stays visible.
pub fn unframe(text: &str) -> (Option<&str>, &str) {
    let (_, text) = auto::told(text);
    if let (Some(_), body) = poke::poked(text) {
        return (None, body);
    }
    text.strip_prefix(CONTEXT_OPEN)
        .and_then(|rest| rest.split_once(CONTEXT_CLOSE))
        .map_or((None, text), |(context, prompt)| (Some(context), prompt))
}

/// How much a prepared view holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most rows kept, from the end; `hidden` counts the others. Where
    /// there are more, up to a quarter fewer are.
    pub rows: usize,
    /// Bytes of an answer or a thought kept, from its end: the end is what
    /// is being read as it streams.
    pub answer: usize,
    /// Bytes of any other text kept: a prompt, a notice, a title.
    pub text: usize,
    /// Lines, and bytes, of a tool's output shown under its title.
    pub tool_lines: usize,
    pub tool_text: usize,
    /// Tool calls one group keeps, from its end; `more` counts the others.
    pub group: usize,
    /// Slash commands, choices of one picker, plan items, queued prompts
    /// and permission questions kept.
    pub commands: usize,
    pub choices: usize,
    pub plan: usize,
    pub queue: usize,
    pub permissions: usize,
    /// Sub-agents listed, the newest; `subagents_before` counts the others.
    pub subagents: usize,
}

impl Limits {
    /// The chat a view shows.
    pub const FULL: Self = Self {
        rows: 200,
        answer: 256 * 1024,
        text: 15 * 1024,
        tool_lines: 6,
        tool_text: 2 * 1024,
        group: 60,
        commands: 200,
        choices: 200,
        plan: 100,
        queue: 50,
        permissions: 16,
        subagents: 100,
    };
    /// A chat in a list: its last few rows, small.
    pub const SHORT: Self = Self {
        rows: 4,
        answer: 2 * 1024,
        text: 1024,
        tool_lines: 0,
        tool_text: 0,
        group: 4,
        commands: 0,
        choices: 0,
        plan: 20,
        queue: 10,
        permissions: 4,
        subagents: 0,
    };
}

/// One chat as a view draws it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChatView {
    /// The agent's display name, such as `Claude`.
    pub agent: String,
    /// `"starting" "idle" "working" "failed" "exited"`.
    pub status: &'static str,
    /// Why it failed or exited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// When the running turn started (Unix ms), while one runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<u64>,
    /// How long it has run, `42s`, once [`clock`] filled it in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_for: Option<String>,
    /// It takes prompts now (perhaps queued behind the running turn).
    pub accepts: bool,
    /// The session's title, as the agent named it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The agent's session id, to continue it later.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Another client drives it; this one only watches.
    pub read_only: bool,
    pub auto_accept: bool,
    /// Rows before the first one kept.
    pub hidden: usize,
    /// Herdr dropped the oldest entries of a long session.
    pub truncated: bool,
    pub rows: Vec<Row>,
    /// Questions waiting for the user, oldest first.
    pub permissions: Vec<PermissionView>,
    /// Messages the agent suggests sending next, while it waits for one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestions: Option<Suggestions>,
    /// Prompts waiting for the running turn, oldest first.
    pub queue: Vec<QueuedView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<Picker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<Picker>,
    /// How long the model thinks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<Picker>,
    /// The session's other settings.
    pub settings: Vec<Picker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<UsageView>,
    /// Slash commands, for completing `/`.
    pub commands: Vec<CommandView>,
    /// Sub-agents and background shells still running.
    /// The first 16.
    pub activities: Vec<ActivityView>,
    /// Every sub-agent running, those `activities` leaves out too.
    #[serde(skip_serializing_if = "is_zero")]
    pub running_subagents: usize,
    /// Every sub-agent of the conversation, ended ones too, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subagents: Vec<SubagentView>,
    /// Sub-agents before the first one listed.
    #[serde(skip_serializing_if = "is_zero")]
    pub subagents_before: usize,
    /// The steps of those a view opened, which whoever prepares the view adds
    /// with [`subagent_steps`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub opened: Vec<SubagentSteps>,
    /// The agent takes a queued prompt into its running turn, so `send_now`
    /// steers rather than stops the turn.
    pub can_steer: bool,
    /// The agents it may switch to while idle, the current one marked;
    /// empty when it cannot switch.
    pub agents: Vec<AgentChoice>,
    /// Pull requests the agent worked on in this chat, oldest first.
    pub pull_requests: Vec<PullRequestView>,
    /// Other apps watching it, such as Sheprd or a phone.
    pub clients: u32,
    /// The key of the row a continued session's earlier conversation ends
    /// at (it came before this chat); a view may fold the rows up to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continued: Option<String>,
    /// One line for a list of chats: what it last said or is doing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    /// The opening of the agent's last answer, plain text of at most 300
    /// bytes, for a list of chats to show what it said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// The agent has said something, and a turn has ended, however `rows`
    /// is cut. Left out while false, as each value takes room in a publish.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub answered: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ended: bool,
    /// The newest entry, whatever `rows` keeps: another one once the user or
    /// the agent added something, so a list can tell a chat moved on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newest: Option<String>,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

/// Prepares `transcript` for a view, within `limits`.
pub fn prepare(transcript: &Transcript, limits: &Limits) -> ChatView {
    let (status, message) = match &transcript.status {
        Status::Starting => ("starting", None),
        Status::Idle => ("idle", None),
        Status::Working => ("working", None),
        Status::Failed { message, .. } => ("failed", Some(text::head(message, limits.text))),
        Status::Exited { message, .. } => ("exited", Some(text::head(message, limits.text))),
    };
    let working = transcript.status == Status::Working;
    let kept = rows::kept(transcript, working, limits);
    let session = transcript.session.as_ref();
    let (subagents, subagents_before) = subagents::subagents(transcript, limits);
    ChatView {
        agent: text::head(agent_label(&transcript.agent), 200),
        status,
        message,
        since_ms: transcript
            .turn
            .filter(|_| working)
            .map(|turn| turn.started_ms),
        working_for: None,
        accepts: transcript.status.accepts_prompts() && !transcript.read_only,
        title: session
            .and_then(|session| session.title.as_deref())
            .map(|title| text::head(title, 500)),
        session: session.map(|session| session.id.clone()),
        read_only: transcript.read_only,
        auto_accept: transcript.auto_accept,
        hidden: kept.hidden,
        truncated: transcript.truncated,
        rows: kept.rows,
        permissions: controls::permissions(transcript, limits),
        suggestions: suggestions(transcript),
        queue: controls::queue(transcript, limits),
        plan: controls::plan(transcript, limits),
        mode: controls::mode(transcript, limits),
        model: controls::option(
            transcript,
            herdr_chat_protocol::OptionCategory::Model,
            limits,
        ),
        effort: controls::option(
            transcript,
            herdr_chat_protocol::OptionCategory::ThoughtLevel,
            limits,
        ),
        settings: controls::settings(transcript, limits),
        usage: transcript.usage.as_ref().map(controls::usage),
        commands: controls::commands(transcript, limits),
        activities: controls::activities(transcript),
        running_subagents: controls::running_subagents(transcript),
        subagents,
        subagents_before,
        opened: Vec::new(),
        can_steer: session.is_some_and(|session| session.can_steer),
        agents: session::agents(transcript),
        pull_requests: session::pull_requests(transcript),
        clients: transcript.clients,
        continued: session::continued(transcript),
        last: kept.last,
        reply: rows::reply(transcript),
        answered: transcript.entries.iter().any(
            |entry| matches!(&entry.kind, EntryKind::Agent { text } if !text.trim().is_empty()),
        ),
        ended: transcript
            .entries
            .iter()
            .any(|entry| matches!(entry.kind, EntryKind::Turn(_))),
        newest: transcript.entries.last().map(rows::key),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
