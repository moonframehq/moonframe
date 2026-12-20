//! Server-side capability enforcement for autonomous AI hook runs.
//!
//! When Moonmail spawns an agent for an incoming email hook, it hands the agent
//! a short-lived `<run_id>:<secret>` token via `MOONMAIL_HOOK_TOKEN` (or
//! `--hook-run`). Every `tools/list` and `tools/call` on `moonmail mcp`
//! verifies the token against SQLite (`ai_hook_runs`), enforces the hook's
//! [`HookProfile`] and [`HookMailScope`], prevents composer focus-stealing,
//! and hard-blocks sending or destructive/UI actions regardless of prompt text.
use {
    anyhow::{Context, Result, bail},
    moonmail_core::{MailRepository, MessageId},
    moonmail_store::{Archive, HookMailScope, HookProfile, HookTokenGrant},
    serde_json::{Map, Value},
    std::{collections::HashSet, fmt, path::Path},
};

pub const ENV_VAR: &str = "MOONMAIL_HOOK_TOKEN";

/// Short-lived runtime credential binding an MCP process to one active hook run.
#[derive(Clone)]
pub struct HookToken {
    pub run_id: i64,
    secret: String,
}

impl fmt::Debug for HookToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HookToken")
            .field("run_id", &self.run_id)
            .field("secret", &"<redacted>")
            .finish()
    }
}

impl HookToken {
    pub fn new(run_id: i64, secret: impl Into<String>) -> Self {
        Self {
            run_id,
            secret: secret.into(),
        }
    }

    pub fn format_wire(&self) -> String {
        format!("{}:{}", self.run_id, self.secret)
    }

    pub fn parse(raw: &str) -> Result<Self> {
        let Some((id_str, secret)) = raw.trim().split_once(':') else {
            bail!("Invalid hook token format");
        };
        let run_id = id_str.parse::<i64>().context("Invalid hook run ID")?;
        anyhow::ensure!(run_id > 0 && !secret.is_empty(), "Invalid hook token");
        Ok(Self {
            run_id,
            secret: secret.to_owned(),
        })
    }

    /// Resolve `--hook-run <token>` from CLI args or `MOONMAIL_HOOK_TOKEN` from env.
    pub fn from_args_or_env(args: &[String]) -> Result<Option<Self>> {
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if let Some(value) = arg.strip_prefix("--hook-run=") {
                return Ok(Some(Self::parse(value)?));
            }
            if arg == "--hook-run" {
                let value = iter.next().context("`--hook-run` needs a token")?;
                return Ok(Some(Self::parse(value)?));
            }
        }
        if let Ok(value) = std::env::var(ENV_VAR)
            && !value.trim().is_empty()
        {
            return Ok(Some(Self::parse(&value)?));
        }
        Ok(None)
    }

    pub fn verify(&self, archive: &Archive) -> Result<HookTokenGrant> {
        archive
            .verify_hook_token(self.run_id, &self.secret)?
            .context("Hook run token is invalid or has expired")
    }
}

/// Exact MCP tool names permitted for a hook's `(profile, mail_scope)` pair.
pub fn allowed_tool_names(profile: HookProfile, scope: HookMailScope) -> Vec<&'static str> {
    let mut tools = vec!["mailboxes", "message", "hook_summary"];
    match scope {
        HookMailScope::Message => {},
        HookMailScope::Thread => tools.push("thread"),
        HookMailScope::Correspondence => {
            tools.push("thread");
            tools.push("correspondence");
        },
        HookMailScope::Archive => {
            tools.push("thread");
            tools.push("correspondence");
            tools.push("search");
        },
    }
    if matches!(profile, HookProfile::Triage | HookProfile::Draft) {
        tools.extend(["set_flag", "set_keyword", "move"]);
        if scope != HookMailScope::Message {
            tools.push("mark_thread");
        }
    }
    if profile == HookProfile::Draft {
        tools.extend(["create_draft", "update_draft"]);
    }
    tools
}

/// Validate a tool call against `grant` and return sanitized arguments.
pub fn authorize_and_prepare(
    root: &Path,
    grant: &HookTokenGrant,
    tool_name: &str,
    args: &Map<String, Value>,
) -> Result<Map<String, Value>> {
    let allowed = allowed_tool_names(grant.profile, grant.mail_scope);
    if !allowed.contains(&tool_name) {
        bail!(
            "Tool `{tool_name}` is not permitted for hook `{}` (profile `{}`, scope `{}`)",
            grant.hook_name,
            grant.profile.as_str(),
            grant.mail_scope.as_str(),
        );
    }

    let mut prepared = args.clone();
    if tool_name == "create_draft" {
        // Autonomous hooks must never pop open composer windows uninvited.
        prepared.insert("open".into(), Value::Bool(false));
    }
    if tool_name == "update_draft" {
        let draft_id = prepared.get("id").and_then(Value::as_str);
        anyhow::ensure!(
            draft_id.is_some() && draft_id == grant.draft_id.as_deref(),
            "Hook runs may only update drafts created during the same run"
        );
    }

    let referenced = referenced_message_ids(tool_name, &prepared)?;
    if !referenced.is_empty() && grant.mail_scope != HookMailScope::Archive {
        // Prevent pivoting: `thread`, `correspondence`, and `mark_thread` may
        // only anchor on the original trigger message, never on a secondary
        // message that could pull in unrelated threads or correspondents.
        if matches!(tool_name, "thread" | "correspondence" | "mark_thread") {
            for id in &referenced {
                if *id != grant.message_id {
                    bail!(
                        "Tool `{tool_name}` may only anchor on the triggering message ({}) under scope `{}`",
                        grant.message_id.0,
                        grant.mail_scope.as_str(),
                    );
                }
            }
        }
        let permitted = permitted_message_ids(root, grant)?;
        for id in &referenced {
            if !permitted.contains(id) {
                bail!(
                    "Message {} is outside hook `{}` mail scope `{}`",
                    id.0,
                    grant.hook_name,
                    grant.mail_scope.as_str(),
                );
            }
        }
    }

    Ok(prepared)
}

/// Return the exact verified thread member IDs inside `grant`'s permitted set
/// so scoped `mark_thread` writes ONLY to verified messages and never touches
/// unchecked members beyond the verification cap.
pub fn verified_thread_ids(root: &Path, grant: &HookTokenGrant) -> Result<Vec<MessageId>> {
    let permitted = permitted_message_ids(root, grant)?;
    let archive = Archive::open_read_only(root)?;
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    if permitted.contains(&grant.message_id) && seen.insert(grant.message_id) {
        ids.push(grant.message_id);
    }
    for row in archive.thread(grant.message_id, 200)? {
        if permitted.contains(&row.id) && seen.insert(row.id) {
            ids.push(row.id);
        }
    }
    Ok(ids)
}

/// Filter expanded read results (`thread`, `correspondence`) against the grant's
/// original permitted message set as defense-in-depth.
pub fn filter_scoped_result(
    root: &Path,
    grant: &HookTokenGrant,
    tool_name: &str,
    mut value: Value,
) -> Result<Value> {
    if grant.mail_scope == HookMailScope::Archive
        || !matches!(tool_name, "thread" | "correspondence")
    {
        return Ok(value);
    }
    let permitted = permitted_message_ids(root, grant)?;
    if let Some(messages) = value.get_mut("messages").and_then(Value::as_array_mut) {
        messages.retain(|row| {
            row.get("id")
                .and_then(Value::as_u64)
                .is_some_and(|id| permitted.contains(&MessageId(id)))
        });
    }
    Ok(value)
}

fn referenced_message_ids(tool_name: &str, args: &Map<String, Value>) -> Result<Vec<MessageId>> {
    let mut ids = Vec::new();
    let parse_one = |value: &Value, key: &str| -> Result<MessageId> {
        let raw = value
            .as_i64()
            .filter(|n| *n > 0)
            .with_context(|| format!("`{key}` must be a positive message ID"))?;
        Ok(MessageId(raw as u64))
    };
    match tool_name {
        "message" | "thread" | "correspondence" | "mark_thread" => {
            if let Some(value) = args.get("id") {
                ids.push(parse_one(value, "id")?);
            }
        },
        "set_flag" | "set_keyword" | "move" => {
            if let Some(list) = args.get("ids").and_then(Value::as_array) {
                for item in list {
                    ids.push(parse_one(item, "ids")?);
                }
            }
        },
        "create_draft" => {
            for key in ["reply_to", "forward_of"] {
                if let Some(value) = args.get(key)
                    && !value.is_null()
                {
                    ids.push(parse_one(value, key)?);
                }
            }
        },
        _ => {},
    }
    Ok(ids)
}

fn permitted_message_ids(root: &Path, grant: &HookTokenGrant) -> Result<HashSet<MessageId>> {
    let mut set = HashSet::new();
    set.insert(grant.message_id);
    if grant.mail_scope == HookMailScope::Message {
        return Ok(set);
    }
    let archive = Archive::open_read_only(root)?;
    for row in archive.thread(grant.message_id, 200)? {
        set.insert(row.id);
    }
    if grant.mail_scope == HookMailScope::Correspondence {
        for row in archive.correspondence(grant.message_id, 200)? {
            set.insert(row.id);
        }
    }
    Ok(set)
}
