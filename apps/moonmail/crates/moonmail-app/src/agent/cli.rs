use {
    super::{
        access::{AccessContext, AgentAuth, known_accounts},
        tools::{Kind, TOOLS, Tool, call_with_auth, find, visible_tools},
    },
    anyhow::{Context, Result, bail},
    moonmail_store::{AgentPreset, AgentRecord, Archive, Capability},
    secrecy::{ExposeSecret, SecretString},
    serde_json::{Map, Value, json},
    std::{path::Path, process::ExitCode},
};

/// `moonmail agent [--key mmk_...] [TOOL [--param value ...]]`
/// plus admin subcommands: `keys`, `permissions`, `access`, `undo`, `tools`, `setup`.
pub fn run(root: &Path, args: &[String]) -> ExitCode {
    let (key, rest) = match extract_key(args) {
        Ok(pair) => pair,
        Err(error) => {
            println!("{}", json!({ "error": format!("{error:#}") }));
            return ExitCode::FAILURE;
        },
    };
    let Some(name) = rest.first().map(String::as_str) else {
        println!("{}", help());
        return ExitCode::SUCCESS;
    };
    let result = match name {
        "help" | "--help" | "-h" => {
            println!("{}", help());
            return ExitCode::SUCCESS;
        },
        "setup" => super::workspace::prepare(root, std::env::var_os("MOONMAIL_DEMO").is_some())
            .map(|dir| {
                let command = dir.join("moonmail").display().to_string();
                json!({
                    "dir": dir.display().to_string(),
                    "command": command,
                    "mcp": {
                        "command": command,
                        "args": ["mcp"],
                        "env": { "MOONMAIL_AGENT_KEY": "<mmk_...>" },
                    },
                    "note": "Create an agent key with `moonmail agent keys create <name>` (or Settings → Agents & MCP) and pass it via MOONMAIL_AGENT_KEY (recommended) or MOONMAIL_AGENT_KEY_FILE. The built-in Moonmail Assistant key is provisioned automatically as read_only.",
                })
            }),
        "keys" => run_keys(root, &rest[1..]),
        "permissions" => run_permissions(root, &rest[1..]),
        "access" => run_access(root, &rest[1..]),
        "undo" => run_undo_command(root, key, &rest[1..]),
        "tools" => run_tools(root, key.as_ref()),
        _ => run_tool(root, key, name, &rest[1..]),
    };
    match result {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            ExitCode::SUCCESS
        },
        Err(error) => {
            println!("{}", json!({ "error": format!("{error:#}") }));
            ExitCode::FAILURE
        },
    }
}

fn run_tools(root: &Path, key: Option<&SecretString>) -> Result<Value> {
    let list: Vec<&'static Tool> = if let Some(secret) = key {
        let access = AccessContext::resolve(root, &AgentAuth::Key(secret.clone()))?;
        visible_tools(&access)
    } else {
        TOOLS.iter().collect()
    };
    Ok(json!({
        "tools": list.into_iter().map(|tool| json!({
            "name": tool.name,
            "description": tool.about,
            "writes": tool.writes(),
            "capability": tool.capability.map(Capability::as_str),
            "parameters": tool.schema(),
        })).collect::<Vec<_>>()
    }))
}

fn run_tool(root: &Path, key: Option<SecretString>, name: &str, rest: &[String]) -> Result<Value> {
    let tool = find(name).context("Unknown tool; run `moonmail agent tools`")?;
    let parsed = parse(tool, rest)?;
    let secret = key.ok_or_else(|| {
        anyhow::anyhow!(
            "Agent API key required: set MOONMAIL_AGENT_KEY (recommended), set MOONMAIL_AGENT_KEY_FILE, or pass `--key mmk_...`. Create one with `moonmail agent keys create <name>` or in Settings → Agents & MCP."
        )
    })?;
    call_with_auth(root, "cli", &AgentAuth::Key(secret), name, &parsed)
}

fn run_keys(root: &Path, args: &[String]) -> Result<Value> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    match sub {
        "list" => {
            let archive = Archive::open(root)?;
            let agents: Vec<_> = archive
                .list_agents()?
                .iter()
                .map(agent_summary_json)
                .collect();
            Ok(json!({
                "enabled": archive.agent_access_enabled()?,
                "agents": agents,
            }))
        },
        "create" => {
            let name = args
                .get(1)
                .context("Usage: moonmail agent keys create NAME [--preset read_only|read_and_organize|full]")?;
            let mut preset = AgentPreset::ReadOnly;
            let mut idx = 2;
            while idx < args.len() {
                if let Some(val) = args[idx].strip_prefix("--preset=") {
                    preset = AgentPreset::parse(val)
                        .context("Preset must be read_only, read_and_organize, or full")?;
                } else if args[idx] == "--preset" {
                    let val = args.get(idx + 1).context("`--preset` needs a value")?;
                    preset = AgentPreset::parse(val)
                        .context("Preset must be read_only, read_and_organize, or full")?;
                    idx += 1;
                } else {
                    bail!("Unexpected argument `{}`", args[idx]);
                }
                idx += 1;
            }
            let mut archive = Archive::open(root)?;
            let accounts = known_accounts(root, &archive)?;
            let (record, secret) = archive.create_agent(name, preset, &accounts)?;
            let exe = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "moonmail".to_owned());
            Ok(json!({
                "agent": agent_summary_json(&record),
                "api_key": secret.expose_secret(),
                "mcp_command": format!("MOONMAIL_AGENT_KEY={} {exe} mcp", secret.expose_secret()),
                "mcp_config": {
                    "command": exe,
                    "args": ["mcp"],
                    "env": { "MOONMAIL_AGENT_KEY": secret.expose_secret() },
                },
                "warning": "Store this key now; Moonmail keeps only its SHA-256 hash and will not show it again. Prefer MOONMAIL_AGENT_KEY over --key so secrets stay out of process arguments.",
            }))
        },
        "rotate" => {
            let target = args
                .get(1)
                .context("Usage: moonmail agent keys rotate NAME_OR_ID")?;
            let mut archive = Archive::open(root)?;
            let (record, secret) = archive.rotate_agent_key(target)?;
            if record.name == super::workspace::BUILTIN_ASSISTANT_NAME {
                super::workspace::write_assistant_key_file(root, &secret)?;
            }
            Ok(json!({
                "agent": agent_summary_json(&record),
                "api_key": secret.expose_secret(),
                "warning": "Previous key is invalidated immediately. Store this key now; it will not be shown again.",
            }))
        },
        "revoke" => {
            let target = args
                .get(1)
                .context("Usage: moonmail agent keys revoke NAME_OR_ID")?;
            let archive = Archive::open(root)?;
            let record = archive.revoke_agent(target)?;
            if record.name == super::workspace::BUILTIN_ASSISTANT_NAME {
                super::workspace::remove_assistant_key_file(root);
            }
            Ok(json!({ "revoked": agent_summary_json(&record) }))
        },
        "remove" | "delete" => {
            let target = args
                .get(1)
                .context("Usage: moonmail agent keys remove NAME_OR_ID")?;
            let archive = Archive::open(root)?;
            let existing = archive.agent_by_id_or_name(target)?;
            archive.delete_agent(target)?;
            if existing
                .as_ref()
                .is_some_and(|record| record.name == super::workspace::BUILTIN_ASSISTANT_NAME)
            {
                super::workspace::remove_assistant_key_file(root);
            }
            Ok(json!({ "removed": target }))
        },
        other => {
            bail!("Unknown keys subcommand `{other}`; use list, create, rotate, revoke, remove")
        },
    }
}

fn run_permissions(root: &Path, args: &[String]) -> Result<Value> {
    let target = args.first().context(
        "Usage: moonmail agent permissions NAME_OR_ID [--account EMAIL] [--preset P] [--grant a,b] [--revoke a,b]",
    )?;
    let mut account: Option<String> = None;
    let mut preset: Option<AgentPreset> = None;
    let mut grants: Vec<Capability> = Vec::new();
    let mut revokes: Vec<Capability> = Vec::new();
    let mut idx = 1;
    while idx < args.len() {
        let arg = &args[idx];
        let (flag, val) = if let Some((k, v)) = arg.split_once('=') {
            (k, v.to_owned())
        } else {
            let next = args
                .get(idx + 1)
                .with_context(|| format!("`{arg}` needs a value"))?
                .clone();
            idx += 1;
            (arg.as_str(), next)
        };
        match flag {
            "--account" => account = Some(val),
            "--preset" => {
                preset = Some(
                    AgentPreset::parse(&val)
                        .context("Preset must be read_only, read_and_organize, or full")?,
                );
            },
            "--grant" => grants.extend(parse_caps(&val)?),
            "--revoke" => revokes.extend(parse_caps(&val)?),
            other => bail!("Unknown option `{other}`"),
        }
        idx += 1;
    }
    let mut archive = Archive::open(root)?;
    if let Some(preset) = preset {
        let accounts = match &account {
            Some(acc) => vec![acc.clone()],
            None => {
                archive.clear_agent_account(target, "*")?;
                known_accounts(root, &archive)?
            },
        };
        let updated = archive.apply_agent_preset(target, preset, &accounts)?;
        return Ok(json!({ "agent": agent_summary_json(&updated) }));
    }
    if !grants.is_empty() || !revokes.is_empty() {
        let accounts = match &account {
            Some(acc) => vec![acc.clone()],
            None => known_accounts(root, &archive)?,
        };
        anyhow::ensure!(
            !accounts.is_empty(),
            "Specify `--account EMAIL` or connect an account first"
        );
        let mut latest = None;
        for acc in &accounts {
            for &cap in &grants {
                latest = Some(archive.set_agent_account_capability(target, acc, cap, true)?);
            }
            for &cap in &revokes {
                latest = Some(archive.set_agent_account_capability(target, acc, cap, false)?);
            }
        }
        if let Some(record) = latest {
            return Ok(json!({ "agent": agent_summary_json(&record) }));
        }
    }
    let record = archive
        .agent_by_id_or_name(target)?
        .context("No agent with that ID or name")?;
    Ok(json!({ "agent": agent_summary_json(&record) }))
}

fn run_access(root: &Path, args: &[String]) -> Result<Value> {
    let archive = Archive::open(root)?;
    match args.first().map(String::as_str) {
        None | Some("status") => Ok(json!({ "enabled": archive.agent_access_enabled()? })),
        Some("on" | "enable" | "true") => {
            archive.set_agent_access_enabled(true)?;
            Ok(json!({ "enabled": true }))
        },
        Some("off" | "disable" | "false") => {
            archive.set_agent_access_enabled(false)?;
            Ok(json!({ "enabled": false }))
        },
        Some(other) => bail!("Unknown access setting `{other}`; use on, off, or status"),
    }
}

/// Dispatch `moonmail agent undo`:
/// - Tool flag form (`--action_id act_...` or `--action_id=act_...`) and any
///   key-authenticated call (`--key`, `MOONMAIL_AGENT_KEY`, `MOONMAIL_AGENT_KEY_FILE`)
///   always route through the scoped `undo` tool so agent ownership and
///   per-account capability checks are enforced.
/// - Positional keyless `moonmail agent undo ACT_ID` runs as the local user.
fn run_undo_command(root: &Path, key: Option<SecretString>, args: &[String]) -> Result<Value> {
    let uses_flags = args.first().is_some_and(|arg| arg.starts_with("--"));
    if uses_flags {
        return run_tool(root, key, "undo", args);
    }
    if key.is_some() {
        let tool_args = match args {
            [action_id] => vec!["--action_id".to_owned(), action_id.clone()],
            _ => args.to_vec(),
        };
        return run_tool(root, key, "undo", &tool_args);
    }
    run_user_undo(root, args)
}

fn run_user_undo(root: &Path, args: &[String]) -> Result<Value> {
    let action_id = args.first().context("Usage: moonmail agent undo ACT_ID")?;
    let (value, summary) =
        super::undo::execute(root, &AccessContext::trusted_local(), action_id, "cli:user")?;
    Archive::open(root)?.record_activity(&moonmail_store::Call {
        source: "cli:user",
        tool: "undo",
        writes: true,
        ok: true,
        summary: &summary,
    })?;
    Ok(value)
}

fn parse_caps(raw: &str) -> Result<Vec<Capability>> {
    raw.split(',')
        .map(|part| {
            Capability::parse(part).with_context(|| {
                format!(
                    "Unknown capability `{part}`; valid: {}",
                    Capability::ALL
                        .iter()
                        .map(|c| c.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
        })
        .collect()
}

fn agent_summary_json(record: &AgentRecord) -> Value {
    let perms: Map<String, Value> = record
        .permissions
        .iter()
        .map(|(account, caps)| {
            (
                account.clone(),
                json!({
                    "effective": caps.effective_names(),
                    "stored": caps.raw_names(),
                }),
            )
        })
        .collect();
    json!({
        "id": record.id,
        "name": record.name,
        "fingerprint": record.key_fingerprint,
        "preset": record.preset,
        "active": record.is_active(),
        "created_at": record.created_at,
        "rotated_at": record.rotated_at,
        "last_used_at": record.last_used_at,
        "revoked_at": record.revoked_at,
        "permissions": perms,
    })
}

/// Pull `--key <mmk_...>` / `--key=<mmk_...>` out of `args`, falling back to
/// `MOONMAIL_AGENT_KEY`. Never returns the key in error strings.
fn extract_key(args: &[String]) -> Result<(Option<SecretString>, Vec<String>)> {
    let mut key: Option<SecretString> = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut idx = 0;
    while idx < args.len() {
        let arg = &args[idx];
        if let Some(val) = arg.strip_prefix("--key=") {
            anyhow::ensure!(!val.is_empty(), "`--key` requires a value");
            key = Some(SecretString::from(val.to_owned()));
        } else if arg == "--key" {
            let val = args.get(idx + 1).context("`--key` requires an agent key")?;
            anyhow::ensure!(!val.is_empty(), "`--key` requires a value");
            key = Some(SecretString::from(val.clone()));
            idx += 1;
        } else {
            rest.push(arg.clone());
        }
        idx += 1;
    }
    if key.is_none()
        && let Ok(env_key) = std::env::var("MOONMAIL_AGENT_KEY")
        && !env_key.trim().is_empty()
    {
        key = Some(SecretString::from(env_key));
    }
    if key.is_none()
        && let Ok(key_file) = std::env::var("MOONMAIL_AGENT_KEY_FILE")
        && !key_file.trim().is_empty()
    {
        key = Some(super::access::read_key_from_file(Path::new(
            key_file.trim(),
        ))?);
    }
    Ok((key, rest))
}

/// `--name value`, `--name=value`, or a bare `--name` for true.
pub fn parse(tool: &Tool, args: &[String]) -> Result<Map<String, Value>> {
    let mut parsed = Map::new();
    let mut rest = args.iter().peekable();
    while let Some(arg) = rest.next() {
        let Some(flag) = arg.strip_prefix("--") else {
            bail!("Unexpected `{arg}`; parameters are `--name value`");
        };
        let (key, inline) = match flag.split_once('=') {
            Some((key, value)) => (key, Some(value.to_owned())),
            None => (flag, None),
        };
        // `--reply-to` and `--reply_to` both name `reply_to`.
        let key = &key.replace('-', "_");
        let param = tool
            .params
            .iter()
            .find(|param| param.name == key)
            .with_context(|| format!("`{}` takes no `--{key}`", tool.name))?;
        let value = match inline {
            Some(value) => Some(value),
            None if param.kind == Kind::Boolean
                && rest.peek().is_none_or(|next| next.starts_with("--")) =>
            {
                None
            },
            None => Some(
                rest.next()
                    .with_context(|| format!("`--{key}` needs a value"))?
                    .clone(),
            ),
        };
        let value = match (param.kind, value) {
            (Kind::Boolean, None) => Value::Bool(true),
            (Kind::Boolean, Some(value)) => match value.as_str() {
                "true" | "yes" | "1" => Value::Bool(true),
                "false" | "no" | "0" => Value::Bool(false),
                _ => bail!("`--{key}` is true or false"),
            },
            (_, None) => bail!("`--{key}` needs a value"),
            (Kind::Integer, Some(value)) => Value::from(
                value
                    .parse::<i64>()
                    .with_context(|| format!("`--{key}` must be an integer"))?,
            ),
            (Kind::Ids, Some(value)) => Value::Array(
                value
                    .split(',')
                    .map(|id| {
                        id.trim()
                            .parse::<i64>()
                            .map(Value::from)
                            .with_context(|| format!("`--{key}` takes IDs such as 4,8,15"))
                    })
                    .collect::<Result<_>>()?,
            ),
            (Kind::Folder, Some(value)) => value
                .parse::<i64>()
                .map_or_else(|_| Value::String(value), Value::from),
            (Kind::Text, Some(value)) => Value::String(value),
            (Kind::Object, Some(value)) => match serde_json::from_str(&value) {
                Ok(Value::Object(object)) => Value::Object(object),
                _ => bail!("`--{key}` takes a JSON object"),
            },
        };
        parsed.insert(key.into(), value);
    }
    if let Some(missing) = tool
        .params
        .iter()
        .find(|param| param.required && !parsed.contains_key(param.name))
    {
        bail!("`{}` needs `--{}`", tool.name, missing.name);
    }
    Ok(parsed)
}

fn help() -> String {
    let mut text = String::from(
        "moonmail agent [--key mmk_...] TOOL [--param value ...]\n\n\
         Admin commands:\n\
           keys list|create|rotate|revoke|remove   Manage per-agent API keys (SHA-256 hashed)\n\
           permissions NAME [--account A] [--preset P] [--grant a,b] [--revoke a,b]\n\
           access on|off|status                    Global agent access switch\n\
           undo ACT_ID                             Reverse a reversible agent action\n\
           tools [--key mmk_...]                   Print JSON Schemas (filtered when --key is set)\n\
           setup                                   Write an agent workspace folder\n\n\
         Tool calls require MOONMAIL_AGENT_KEY (recommended), MOONMAIL_AGENT_KEY_FILE, or `--key mmk_...`. Capabilities are enforced server-side per account.\n\
         `MOONMAIL_AGENT_KEY=mmk_... moonmail mcp` serves the same tools over MCP (stdio).\n\n",
    );
    for tool in TOOLS {
        text.push_str(&format!(
            "  {}{}  {}\n",
            tool.name,
            if tool.writes() { "*" } else { "" },
            tool.about
        ));
        for param in tool.params {
            text.push_str(&format!(
                "      --{}{}  {}\n",
                param.name,
                if param.required { "" } else { " (optional)" },
                param.about
            ));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn flags_follow_each_parameter_kind() -> Result<()> {
        let tool = find("move").context("move")?;
        let parsed = parse(tool, &strings(&["--ids", "4,8", "--to", "archive"]))?;
        assert_eq!(parsed["ids"], json!([4, 8]));
        assert_eq!(parsed["to"], json!("archive"));
        let parsed = parse(tool, &strings(&["--ids=15", "--to=12", "--from", "3"]))?;
        assert_eq!(parsed["from"], json!(3));
        assert_eq!(parsed["to"], json!(12));
        assert!(parse(tool, &strings(&["--to", "archive"])).is_err());
        assert!(parse(tool, &strings(&["--ids", "x", "--to", "1"])).is_err());
        assert!(parse(tool, &strings(&["--nope", "1"])).is_err());

        let search = find("search").context("search")?;
        let parsed = parse(search, &strings(&["--unread", "--query", "from:alice"]))?;
        assert_eq!(parsed["unread"], json!(true));
        assert_eq!(parsed["query"], json!("from:alice"));
        let parsed = parse(search, &strings(&["--unread", "false"]))?;
        assert_eq!(parsed["unread"], json!(false));
        Ok(())
    }

    #[test]
    fn cli_enforces_keys_and_permissions_server_side() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        moonmail_store::seed_demo(&mut archive, &moonmail_store::FileBlobs::new(dir.path()))?;
        drop(archive);

        // Keyless tool invocation is rejected.
        assert!(run_tool(dir.path(), None, "mailboxes", &[]).is_err());

        // Create a read-only key via CLI handler.
        let created = run_keys(dir.path(), &strings(&["create", "Codex"]))?;
        let raw_key = created["api_key"].as_str().context("api_key")?.to_owned();
        assert!(raw_key.starts_with("mmk_"));
        let secret = SecretString::from(raw_key);

        // Read succeeds; write is denied server-side.
        assert!(run_tool(dir.path(), Some(secret.clone()), "mailboxes", &[]).is_ok());
        assert!(
            run_tool(
                dir.path(),
                Some(secret.clone()),
                "set_flag",
                &strings(&["--ids", "1", "--flag", "seen", "--value", "true"]),
            )
            .is_err()
        );

        // Grant `flags` via permissions command; now set_flag succeeds and returns act_*.
        run_permissions(dir.path(), &strings(&["Codex", "--grant", "flags"]))?;
        let flag_res = run_tool(
            dir.path(),
            Some(secret.clone()),
            "set_flag",
            &strings(&["--ids", "1", "--flag", "seen", "--value", "true"]),
        )?;
        let action_id = flag_res["action_id"].as_str().context("action_id")?;
        assert!(action_id.starts_with("act_"));

        // Another agent cannot undo Codex's action via either flag or positional form.
        let other = run_keys(dir.path(), &strings(&["create", "OtherAgent"]))?;
        let other_secret = SecretString::from(other["api_key"].as_str().context("key")?.to_owned());
        assert!(
            run_undo_command(
                dir.path(),
                Some(other_secret.clone()),
                &strings(&["--action_id", action_id]),
            )
            .is_err()
        );
        assert!(run_undo_command(dir.path(), Some(other_secret), &strings(&[action_id])).is_err());
        // Keyless `--action_id` requires an agent key.
        assert!(run_undo_command(dir.path(), None, &strings(&["--action_id", action_id])).is_err());

        // Documented shell fallback `moonmail agent undo --action_id act_...` works with key.
        let undone_by_agent = run_undo_command(
            dir.path(),
            Some(secret.clone()),
            &strings(&["--action_id", action_id]),
        )?;
        assert_eq!(undone_by_agent["undone"], action_id);

        // Positional user CLI undo still works without a key.
        let flag_res2 = run_tool(
            dir.path(),
            Some(secret),
            "set_flag",
            &strings(&["--ids", "1", "--flag", "seen", "--value", "true"]),
        )?;
        let action_id2 = flag_res2["action_id"].as_str().context("action_id2")?;
        let undone = run_undo_command(dir.path(), None, &strings(&[action_id2]))?;
        assert_eq!(undone["undone"], action_id2);
        Ok(())
    }
}
