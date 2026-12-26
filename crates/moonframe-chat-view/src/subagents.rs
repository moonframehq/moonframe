//! The sub-agents of a whole conversation, running and ended, each under the
//! prompt it was started for, and the steps of the one a view opened.
//!
//! They come from the calls that started them, which a transcript keeps, and
//! not only from its activities, of which it keeps the last few.

use {
    crate::{ChatView, Limits, text, tool, unframe},
    herdr_chat_protocol::{
        Activity, ActivityState, EntryKind, Status, Tool, ToolContent, ToolKind, ToolStatus,
        Transcript,
    },
    serde::Serialize,
    std::collections::HashMap,
};

/// Bytes of a name, and of the line under it.
const MAX_LABEL: usize = 200;
/// Bytes of the result shown with the steps: under what one text may hold.
const MAX_RESULT: usize = 12 * 1024;
/// Steps listed of one, from the end.
const MAX_STEPS: usize = 100;
/// What the call of one sent to the background answers at once, which is not
/// its result.
const LAUNCHED: &str = "Async agent launched";

/// One sub-agent of the conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SubagentView {
    pub call_id: String,
    pub label: String,
    /// `"running" "done" "failed" "stopped"`, or `"unknown"` for one sent to
    /// the background whose end the agent does not tell.
    pub status: &'static str,
    /// Its current step, or how its result starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
    /// When it ended, where that is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    /// How long it took, or has run once [`crate::clock`] filled it in;
    /// `None` when that is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub took: Option<String>,
    /// The row of the prompt it was started for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    /// That prompt's first line, on the first sub-agent of each.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// `{ stop_activity = call_id, chat }` ends it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stoppable: bool,
}

/// What one sub-agent did, for the view that opened it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SubagentSteps {
    pub call_id: String,
    /// Oldest first.
    pub steps: Vec<StepView>,
    /// Steps before the first one listed.
    pub earlier: usize,
    /// What it answered, once it has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StepView {
    /// As [`crate::ToolView`]'s.
    pub kind: &'static str,
    pub title: String,
    /// `"pending" "running" "done" "failed"`.
    pub status: &'static str,
}

/// The conversation's last sub-agents, oldest first, and how many came
/// before those `limits` keep.
pub(crate) fn subagents(transcript: &Transcript, limits: &Limits) -> (Vec<SubagentView>, usize) {
    if limits.subagents == 0 {
        return (Vec::new(), 0);
    }
    let activities: HashMap<&str, &Activity> = transcript
        .activities
        .iter()
        .map(|activity| (activity.call_id.as_str(), activity))
        .collect();
    let mut prompt = None;
    let mut found = Vec::new();
    for entry in &transcript.entries {
        match &entry.kind {
            EntryKind::User { text, .. } => prompt = Some((entry, text)),
            EntryKind::Tool(tool) if tool.kind == ToolKind::Subagent => found.push((tool, prompt)),
            _ => {},
        }
    }
    let before = found.len().saturating_sub(limits.subagents);
    let working = transcript.status == Status::Working;
    let mut views: Vec<SubagentView> = Vec::with_capacity(found.len() - before);
    for (tool, prompt) in found.drain(before..) {
        let activity = activities.get(tool.call_id.as_str()).copied();
        let mut view = view(tool, activity, working);
        view.turn = prompt.map(|(entry, _)| crate::rows::key(entry));
        if views.last().is_none_or(|last| last.turn != view.turn) {
            view.prompt = prompt.and_then(|(_, text)| text::first_line(unframe(text).1, MAX_LABEL));
        }
        views.push(view);
    }
    (views, before)
}

/// The steps and the result of the sub-agent `call`, if there is one.
pub fn steps(transcript: &Transcript, call: &str) -> Option<SubagentSteps> {
    let tools = || {
        transcript
            .entries
            .iter()
            .filter_map(|entry| match &entry.kind {
                EntryKind::Tool(tool) => Some(tool),
                _ => None,
            })
    };
    let own = tools().find(|tool| tool.call_id == call && tool.kind == ToolKind::Subagent)?;
    let mut steps: Vec<StepView> = tools()
        .filter(|tool| tool.parent.as_deref() == Some(call))
        .map(|step| StepView {
            kind: tool::kind_name(step.kind),
            title: label(step),
            status: tool::status_name(step.status),
        })
        .collect();
    let earlier = steps.len().saturating_sub(MAX_STEPS);
    steps.drain(..earlier);
    Some(SubagentSteps {
        call_id: text::head(call, 256),
        steps,
        earlier,
        result: result(own).map(|result| text::head(result, MAX_RESULT)),
    })
}

/// Those `view` says still run are stopped: the program that ran them is gone.
pub fn stop(view: &mut ChatView) {
    for one in &mut view.subagents {
        if one.status == "running" {
            one.status = "stopped";
            one.stoppable = false;
        }
    }
}

fn view(tool: &Tool, activity: Option<&Activity>, working: bool) -> SubagentView {
    let status = status(tool, activity, working);
    let said = activity.and_then(|activity| activity.detail.as_deref());
    let detail = if status == "running" {
        said.and_then(|said| text::first_line(&text::called(said), MAX_LABEL))
    } else {
        result(tool)
            .and_then(|result| text::plain(result, MAX_LABEL))
            .or_else(|| said.and_then(|said| text::first_line(&text::called(said), MAX_LABEL)))
    };
    let took = activity
        .and_then(|activity| Some(activity.finished_ms?.saturating_sub(activity.started_ms)))
        .map(text::duration);
    SubagentView {
        call_id: text::head(&tool.call_id, 256),
        label: activity
            .and_then(|activity| text::first_line(&activity.label, MAX_LABEL))
            .unwrap_or_else(|| label(tool)),
        status,
        detail,
        started_ms: activity
            .map(|activity| activity.started_ms)
            .or(tool.started_ms),
        ended_ms: activity.and_then(|activity| activity.finished_ms),
        took,
        turn: None,
        prompt: None,
        stoppable: activity.is_some_and(|activity| activity.stoppable),
    }
}

/// Its activity knows best: the call of one in the background is over at once.
fn status(tool: &Tool, activity: Option<&Activity>, working: bool) -> &'static str {
    if let Some(activity) = activity {
        return match activity.state {
            ActivityState::Running => "running",
            ActivityState::Finished => "done",
            ActivityState::Failed => "failed",
            ActivityState::Killed => "stopped",
        };
    }
    match tool.status {
        ToolStatus::Failed => "failed",
        ToolStatus::Completed if launched(tool) => "unknown",
        ToolStatus::Completed => "done",
        ToolStatus::Pending | ToolStatus::InProgress if working => "running",
        ToolStatus::Pending | ToolStatus::InProgress => "stopped",
    }
}

fn label(tool: &Tool) -> String {
    text::first_line(&text::called(&tool.title), MAX_LABEL).unwrap_or_default()
}

fn answers(tool: &Tool) -> impl Iterator<Item = &str> {
    tool.content.iter().filter_map(|item| match item {
        ToolContent::Text { text } if !text.trim().is_empty() => Some(text.as_str()),
        _ => None,
    })
}

fn launched(tool: &Tool) -> bool {
    answers(tool).any(|text| text.trim_start().starts_with(LAUNCHED))
}

/// What it answered, once its call is over.
fn result(tool: &Tool) -> Option<&str> {
    if tool::running(tool.status) || launched(tool) {
        return None;
    }
    answers(tool).last()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
