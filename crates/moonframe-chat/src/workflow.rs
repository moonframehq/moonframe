//! Simple's private workflow library and headless command. No workflow data
//! is published through app.chat, retained topics or the agent's app tools.
// keep-sorted start
mod cli;
mod headless;
mod library;
pub(super) mod portable;
mod spec;
#[cfg(test)]
mod tests;
// keep-sorted end

pub use cli::run;

use {
    crate::{Chats, Shared, lock, send_to},
    anyhow::{Context, Result, bail, ensure},
    herdr_chat_protocol::{EntryKind, OptionCategory},
    moonframe_chat_view::{auto, poke, scheduled, unframe},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    spec::Spec,
    std::path::Path,
};

const PAGE: &str = "shell/workflow-library#library";

impl Chats {
    pub(super) fn workflow(&self, host: &Handle, from: &str, request: &Value) {
        if !portable::allows(from, request)
            || !self.starters.allows(from)
            || host.settings().get("workflows").and_then(|v| v.as_str()) != Some("shell")
        {
            return;
        }
        let result = self
            .store
            .as_deref()
            .context("No local workflow storage")
            .and_then(|store| handle(&store.with_extension("workflows"), &self.state, request));
        // Never put instructions on a topic. Only the mounted guarded form
        // gets the draft. Its usual Save click binds the chosen chat.
        let mut reply = match result {
            Ok(value) if request["op"] == "schedule" => {
                send_to(host, host.origin(), "schedules#shown", &value);
                json!({"workflow_reply":"schedule","data":{}})
            },
            Ok(value) => json!({"workflow_reply":request["op"],"data":value}),
            Err(e) => json!({"workflow_reply":request["op"],"error":format!("{e:#}")}),
        };
        if let Some(ticket) = request.get("ticket") {
            reply["ticket"] = ticket.clone();
        }
        send_to(host, host.origin(), from, &reply);
    }
}

fn draft(shared: &Shared, id: &str) -> Result<Value> {
    let state = lock(shared);
    let chat = state
        .chat(id)
        .filter(|c| c.owner == "shell")
        .context("Open the chat first")?;
    let tr = chat
        .transcript
        .as_ref()
        .context("Wait for the chat to load")?;
    let prompt = tr
        .entries
        .iter()
        .rev()
        .find_map(|e| {
            let EntryKind::User {
                text,
                files: 0,
                guest: None,
                ..
            } = &e.kind
            else {
                return None;
            };
            if auto::told(text).0 == Some(auto::Sender::Auto)
                || poke::poked(text).0.is_some()
                || scheduled::is_delivery(text)
            {
                return None;
            }
            let visible = unframe(text).1.trim();
            (!visible.is_empty() && !visible.starts_with(['!', '/'])).then_some(visible)
        })
        .context("No plain prompt found. Create a workflow from scratch instead.")?;
    ensure!(
        prompt.len() <= spec::LIMIT,
        "Prompt too long. Copy just the instructions you need."
    );
    let title = prompt
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(40)
        .collect::<String>();
    Ok(
        json!({"spec":{"title":title,"instructions":prompt,"agent":chat.agent,
        "model":tr.current_choice(OptionCategory::Model).unwrap_or("")}}),
    )
}

fn handle(dir: &Path, shared: &Shared, r: &Value) -> Result<Value> {
    let op = r["op"].as_str().unwrap_or_default();
    match op {
        "receive" => return portable::receive(dir, r),
        "draft" => return draft(shared, r["chat"].as_str().context("Open a chat first")?),
        "import" => {
            return Ok(json!({"spec":Spec::parse(r["text"].as_str().context("Paste JSON")?)?}));
        },
        "save" | "delete" => return library::change(dir, r),
        _ => {},
    }
    let items = library::read(dir)?;
    if op == "list" {
        return Ok(library::list(&items));
    }
    let item = library::get(&items, r["id"].as_str().context("Select a workflow")?)?;
    let spec = &item.spec;
    let parameters = spec.parameters()?;
    if op == "open" {
        let slots: Vec<_> = parameters
            .into_iter()
            .map(|(name, default)| json!({"name":name,"default":default}))
            .collect();
        return Ok(json!({"item":item,"parameters":slots}));
    }
    ensure!(
        r["revision"] == item.revision,
        "Workflow changed. Open it again."
    );
    match op {
        "share" => Ok(json!({"text":serde_json::to_string_pretty(spec)?})),
        "prepare" | "schedule" => {
            let mut values = std::collections::BTreeMap::new();
            for (name, value) in r["values"].as_object().into_iter().flatten() {
                values.insert(
                    name.clone(),
                    value
                        .as_str()
                        .context("Parameters must be text")?
                        .to_owned(),
                );
            }
            let prompt = spec.prompt(&values)?;
            if op == "schedule" {
                ensure!(
                    prompt.chars().count() <= 4096,
                    "Schedules accept up to 4096 characters. Shorten the instructions."
                );
                return Ok(
                    json!({"workflow_draft":{"title":spec.title,"text":prompt,"chat":r["chat"]}}),
                );
            }
            Ok(json!({"prompt":prompt}))
        },
        _ => bail!("Unknown workflow action"),
    }
}
