use {
    super::{
        access::{AccessContext, AgentAuth},
        args::Args,
        read, requests,
        tools::{Effect, Kind, TOOLS, Tool},
        undo::UndoPayload,
        write,
    },
    anyhow::{Result, bail},
    serde_json::{Map, Value, json},
    std::path::Path,
};

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name)
}

/// Tools visible to `access`, filtered dynamically to its granted capabilities.
pub fn visible_tools(access: &AccessContext) -> Vec<&'static Tool> {
    TOOLS
        .iter()
        .filter(|tool| access.tool_visible(tool))
        .collect()
}

impl Tool {
    /// The parameters as a JSON Schema object.
    pub fn schema(&self) -> Value {
        let mut properties = Map::new();
        for param in self.params {
            let kind = match param.kind {
                Kind::Text => json!({ "type": "string" }),
                Kind::Integer => json!({ "type": "integer" }),
                Kind::Boolean => json!({ "type": "boolean" }),
                Kind::Ids => {
                    json!({ "type": "array", "items": { "type": "integer" }, "maxItems": 100 })
                },
                Kind::Folder => json!({ "type": ["integer", "string"] }),
                Kind::Object => json!({ "type": "object" }),
            };
            let mut kind = kind;
            kind["description"] = json!(param.about);
            properties.insert(param.name.into(), kind);
        }
        let required: Vec<_> = self
            .params
            .iter()
            .filter(|param| param.required)
            .map(|param| param.name)
            .collect();
        json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
    }
}

/// Internal trusted tool runner (used by in-process tests).
#[cfg(test)]
pub fn call(root: &Path, source: &str, name: &str, args: &Map<String, Value>) -> Result<Value> {
    call_with_auth(root, source, &AgentAuth::TrustedLocal, name, args)
}

/// Authenticate, enforce per-account permissions, run a tool, log the call,
/// and record a typed `act_*` action ID (with undo payload if reversible).
pub fn call_with_auth(
    root: &Path,
    source: &str,
    auth: &AgentAuth,
    name: &str,
    args: &Map<String, Value>,
) -> Result<Value> {
    let Some(tool) = find(name) else {
        bail!("Unknown tool `{name}`; run `moonmail agent tools`");
    };
    let access = AccessContext::resolve(root, auth)?;
    let source_label = access.source_label(source);
    let result = if !access.tool_visible(tool) {
        Err(anyhow::anyhow!(
            "Permission denied: tool `{name}` is not granted to this agent key. Update permissions in Settings → Agents & MCP."
        ))
    } else {
        run(root, &source_label, &access, tool, args)
    };
    let summary = match &result {
        Ok(outcome) => outcome.summary.clone(),
        Err(error) => format!("{error:#}"),
    };
    let mut archive = moonmail_store::Archive::open(root)?;
    let call = moonmail_store::Call {
        source: &source_label,
        tool: name,
        writes: tool.writes(),
        ok: result.is_ok(),
        summary: &summary,
    };
    match result {
        Ok(mut outcome) => {
            if tool.writes() && name != "undo" {
                let undo_json = outcome
                    .undo
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?;
                let reversible = undo_json.is_some();
                let (_, action_id) = archive.record_activity_and_action(
                    &call,
                    access.agent_id(),
                    &outcome.account,
                    undo_json.as_deref(),
                )?;
                if let Some(obj) = outcome.value.as_object_mut() {
                    obj.insert("action_id".into(), json!(action_id));
                    obj.insert("reversible".into(), json!(reversible));
                }
            } else {
                archive.record_activity_for(&call, access.agent_id())?;
            }
            Ok(outcome.value)
        },
        Err(error) => {
            archive.record_activity_for(&call, access.agent_id())?;
            Err(error)
        },
    }
}

struct RunOutcome {
    value: Value,
    summary: String,
    account: String,
    undo: Option<UndoPayload>,
}

/// Run a tool under a verified autonomous hook grant, enforcing profile/scope
/// limits server-side and recording actions on the active hook run.
pub fn call_scoped(
    root: &Path,
    grant: &moonmail_store::HookTokenGrant,
    name: &str,
    args: &Map<String, Value>,
) -> Result<Value> {
    let prepared = super::scope::authorize_and_prepare(root, grant, name, args)?;
    let source = format!("hook:{}", grant.hook_id);
    if name == "hook_summary" {
        let summary = prepared
            .get("summary")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("`hook_summary` needs `--summary`"))?;
        let mut archive = moonmail_store::Archive::open(root)?;
        archive.record_hook_summary(grant.run_id, summary)?;
        archive.record_activity(&moonmail_store::Call {
            source: &source,
            tool: name,
            writes: true,
            ok: true,
            summary: &format!("Hook summary: {summary}"),
        })?;
        return Ok(json!({ "recorded": true }));
    }
    // Under non-archive mail scopes, apply `mark_thread` strictly to the
    // verified member IDs in one atomic transaction (never uncapped `set_thread_seen`).
    if name == "mark_thread" && grant.mail_scope != moonmail_store::HookMailScope::Archive {
        let read = prepared
            .get("read")
            .and_then(Value::as_bool)
            .ok_or_else(|| anyhow::anyhow!("`mark_thread` needs `--read`"))?;
        let ids = super::scope::verified_thread_ids(root, grant)?;
        let mut archive = moonmail_store::Archive::open(root)?;
        let updated = archive.set_seen_for_ids(&ids, read)?;
        let what = if read { "read" } else { "unread" };
        let summary = format!("Marked {updated} verified thread message(s) {what}");
        archive.record_activity(&moonmail_store::Call {
            source: &source,
            tool: name,
            writes: true,
            ok: true,
            summary: &summary,
        })?;
        archive.append_hook_action(grant.run_id, &summary)?;
        return Ok(json!({ "updated": updated }));
    }
    let value = call_with_auth(root, &source, &AgentAuth::TrustedLocal, name, &prepared)?;
    let value = super::scope::filter_scoped_result(root, grant, name, value)?;
    let mut archive = moonmail_store::Archive::open(root)?;
    if name == "create_draft"
        && let Some(draft_id) = value.get("id").and_then(Value::as_str)
    {
        archive.record_hook_draft(grant.run_id, draft_id)?;
    }
    let detail: String = format!("{name} {}", Value::Object(prepared))
        .chars()
        .take(200)
        .collect();
    archive.append_hook_action(grant.run_id, &detail)?;
    Ok(value)
}

fn run(
    root: &Path,
    source: &str,
    access: &AccessContext,
    tool: &Tool,
    args: &Map<String, Value>,
) -> Result<RunOutcome> {
    if let Some(key) = args
        .keys()
        .find(|key| !tool.params.iter().any(|param| param.name == key.as_str()))
    {
        bail!("`{}` takes no `{key}`", tool.name);
    }
    let summary = || {
        let shown = Value::Object(args.clone()).to_string();
        let shown: String = shown.chars().take(200).collect();
        format!("{} {shown}", tool.name)
    };
    let args = Args(args);
    match tool.effect {
        Effect::Read => read::call(root, access, tool.name, &args).map(|value| RunOutcome {
            value,
            summary: summary(),
            account: String::new(),
            undo: None,
        }),
        Effect::Show | Effect::Act => requests::call(root, source, access, tool.name, &args).map(
            |(value, summary, account)| RunOutcome {
                value,
                summary,
                account,
                undo: None,
            },
        ),
        Effect::Write => {
            write::call(root, source, access, tool.name, &args).map(|outcome| RunOutcome {
                value: outcome.value,
                summary: outcome.summary,
                account: outcome.account,
                undo: outcome.undo,
            })
        },
    }
}
