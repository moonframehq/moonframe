//! The folder the assistant's agent works in: a `moonmail` command bound to
//! this archive, the guide agents read on start (with every tool, from the
//! tool table), and each agent's project configuration naming Moonmail's MCP
//! server. Claude's also allows the read-only tools and asks before each
//! writing one. Rewritten at each launch so it follows the running binary.

use {
    super::{access::known_accounts, tools::TOOLS},
    anyhow::Result,
    moonmail_store::{AgentPreset, Archive},
    secrecy::{ExposeSecret, SecretString},
    serde_json::json,
    std::{
        io::Write,
        path::{Path, PathBuf},
    },
};

const GUIDE: &str = include_str!("guide.md");

/// Built-in agent identity provisioned for Moonmail's embedded Assistant pane.
/// Defaults to `read_only` so the assistant works out of the box without
/// risking unintended writes; users can grant more capabilities or revoke it in
/// Settings → Agents & MCP.
pub const BUILTIN_ASSISTANT_NAME: &str = "Moonmail Assistant";

/// Location of the built-in Assistant's `0o600` key file (outside `root/agent/`).
pub fn assistant_key_path(root: &Path) -> PathBuf {
    root.join("assistant-agent.key")
}

/// Write `secret` to `assistant-agent.key` with owner-only (`0o600`) permissions.
pub fn write_assistant_key_file(root: &Path, secret: &SecretString) -> Result<()> {
    let path = assistant_key_path(root);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(secret.expose_secret().as_bytes())?;
    file.write_all(b"\n")?;
    Ok(())
}

/// Delete `assistant-agent.key` if present (called on revoke/remove).
pub fn remove_assistant_key_file(root: &Path) {
    let _ = std::fs::remove_file(assistant_key_path(root));
}

/// Provision or verify the built-in Assistant agent key without ever
/// resurrecting a user-revoked agent.
fn ensure_assistant_key(root: &Path) -> Result<Option<PathBuf>> {
    let mut archive = Archive::open(root)?;
    let path = assistant_key_path(root);
    match archive.agent_by_id_or_name(BUILTIN_ASSISTANT_NAME)? {
        Some(existing) if !existing.is_active() => {
            remove_assistant_key_file(root);
            Ok(None)
        },
        Some(existing) => {
            if let Ok(secret) = super::access::read_key_from_file(&path)
                && archive
                    .authenticate_agent(&secret)?
                    .is_some_and(|authed| authed.id == existing.id)
            {
                return Ok(Some(path));
            }
            let (_, secret) = archive.rotate_agent_key(&existing.id)?;
            write_assistant_key_file(root, &secret)?;
            Ok(Some(path))
        },
        None => {
            if archive.assistant_dismissed()? {
                remove_assistant_key_file(root);
                return Ok(None);
            }
            let accounts = known_accounts(root, &archive)?;
            let (_, secret) =
                archive.create_agent(BUILTIN_ASSISTANT_NAME, AgentPreset::ReadOnly, &accounts)?;
            write_assistant_key_file(root, &secret)?;
            Ok(Some(path))
        },
    }
}

pub(crate) fn instructions() -> String {
    GUIDE.replace("{TOOLS}", &tool_list())
}

pub fn prepare(root: &Path, demo: bool) -> Result<PathBuf> {
    let dir = root.join("agent");
    std::fs::create_dir_all(&dir)?;
    let key_file = ensure_assistant_key(root)?;
    let exe = std::env::current_exe()?;
    let command = write_wrapper(&dir, root, &exe, demo, key_file.as_deref())?;
    let guide = instructions();
    for name in ["AGENTS.md", "CLAUDE.md"] {
        write_if_changed(&dir.join(name), &guide)?;
    }
    let program = command.display().to_string();
    let json = |value: serde_json::Value| serde_json::to_string_pretty(&value);
    // Claude Code: the project's MCP servers, enabled without a prompt.
    write_if_changed(
        &dir.join(".mcp.json"),
        &json(
            json!({ "mcpServers": { "moonmail": { "type": "stdio", "command": program, "args": ["mcp"] } } }),
        )?,
    )?;
    let names = |writes: bool| -> Vec<String> {
        TOOLS
            .iter()
            .filter(|tool| tool.writes() == writes)
            .map(|tool| format!("mcp__moonmail__{}", tool.name))
            .collect()
    };
    std::fs::create_dir_all(dir.join(".claude"))?;
    write_if_changed(
        &dir.join(".claude/settings.json"),
        &json(json!({
            "enableAllProjectMcpServers": true,
            "enabledMcpjsonServers": ["moonmail"],
            "permissions": { "allow": names(false), "ask": names(true) },
        }))?,
    )?;
    // Gemini CLI asks before each MCP call unless a server is trusted.
    std::fs::create_dir_all(dir.join(".gemini"))?;
    write_if_changed(
        &dir.join(".gemini/settings.json"),
        &json(json!({ "mcpServers": { "moonmail": { "command": program, "args": ["mcp"] } } }))?,
    )?;
    // OpenCode reads the folder's opencode.json.
    write_if_changed(
        &dir.join("opencode.json"),
        &json(json!({
            "$schema": "https://opencode.ai/config.json",
            "mcp": { "moonmail": { "type": "local", "command": [program, "mcp"], "enabled": true } },
        }))?,
    )?;
    // Codex reads a project's .codex/config.toml once the project is trusted.
    std::fs::create_dir_all(dir.join(".codex"))?;
    write_if_changed(
        &dir.join(".codex/config.toml"),
        &format!(
            "[mcp_servers.moonmail]\ncommand = {}\nargs = [\"mcp\"]\n",
            serde_json::to_string(&program)?
        ),
    )?;
    Ok(dir)
}

/// Every tool, for the guide.
fn tool_list() -> String {
    let mut text = String::new();
    for tool in TOOLS {
        text.push_str(&format!(
            "- `{}`{}: {}\n",
            tool.name,
            if tool.writes() { " (**writes**)" } else { "" },
            tool.about
        ));
        for param in tool.params {
            text.push_str(&format!(
                "  - `{}`{}: {}\n",
                param.name,
                if param.required { "" } else { " (optional)" },
                param.about
            ));
        }
    }
    text
}

fn write_if_changed(path: &Path, contents: &str) -> Result<()> {
    if std::fs::read_to_string(path).ok().as_deref() != Some(contents) {
        std::fs::write(path, contents)?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn write_wrapper(
    dir: &Path,
    root: &Path,
    exe: &Path,
    demo: bool,
    key_file: Option<&Path>,
) -> Result<PathBuf> {
    let command = dir.join("moonmail");
    let key_block = key_file.map_or_else(String::new, |path| {
        format!(
            "if [ -z \"${{MOONMAIL_AGENT_KEY:-}}\" ] && [ -z \"${{MOONMAIL_AGENT_KEY_FILE:-}}\" ] && [ -z \"${{MOONMAIL_HOOK_TOKEN:-}}\" ]; then\n  export MOONMAIL_AGENT_KEY_FILE={}\nfi\n",
            quote(&path.display().to_string()),
        )
    });
    write_if_changed(
        &command,
        &format!(
            "#!/bin/sh\n# Moonmail bound to this archive; regenerated at each launch.\n{key_block}{}MOONMAIL_DATA_DIR={} exec {} \"$@\"\n",
            if demo { "MOONMAIL_DEMO=1 " } else { "" },
            quote(&root.display().to_string()),
            quote(&exe.display().to_string()),
        ),
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(command)
}

#[cfg(windows)]
fn write_wrapper(
    dir: &Path,
    root: &Path,
    exe: &Path,
    demo: bool,
    key_file: Option<&Path>,
) -> Result<PathBuf> {
    let command = dir.join("moonmail.cmd");
    let demo_line = if demo {
        "set \"MOONMAIL_DEMO=1\"\r\n"
    } else {
        ""
    };
    let key_line = key_file.map_or_else(String::new, |path| {
        format!(
            "if \"%MOONMAIL_AGENT_KEY%\"==\"\" if \"%MOONMAIL_AGENT_KEY_FILE%\"==\"\" if \"%MOONMAIL_HOOK_TOKEN%\"==\"\" set \"MOONMAIL_AGENT_KEY_FILE={}\"\r\n",
            quote_cmd(&path.display().to_string()),
        )
    });
    write_if_changed(
        &command,
        &format!(
            "@echo off\r\nrem Moonmail bound to this archive; regenerated at each launch.\r\n{key_line}{demo_line}set \"MOONMAIL_DATA_DIR={}\"\r\n\"{}\" %*\r\n",
            quote_cmd(&root.display().to_string()),
            quote_cmd(&exe.display().to_string()),
        ),
    )?;
    Ok(command)
}

/// A POSIX shell single-quoted word.
#[cfg(not(windows))]
fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// Escape percent signs for a Windows cmd.exe double-quoted value.
#[cfg(windows)]
fn quote_cmd(value: &str) -> String {
    value.replace('%', "%%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_binds_the_archive_and_quotes_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("it's mail");
        let agent = prepare(&root, false)?;
        #[cfg(not(windows))]
        {
            let script = std::fs::read_to_string(agent.join("moonmail"))?;
            assert!(script.contains(r"MOONMAIL_DATA_DIR='"));
            assert!(script.contains(r"it'\''s mail'"));
        }
        #[cfg(windows)]
        {
            let script = std::fs::read_to_string(agent.join("moonmail.cmd"))?;
            assert!(script.contains("MOONMAIL_DATA_DIR="));
            assert!(script.contains("it's mail"));
        }
        assert!(
            std::fs::read_to_string(agent.join("CLAUDE.md"))?.contains("./moonmail agent TOOL")
        );
        let guide = std::fs::read_to_string(agent.join("CLAUDE.md"))?;
        assert_eq!(guide, instructions());
        assert_eq!(guide, std::fs::read_to_string(agent.join("AGENTS.md"))?);
        assert!(guide.contains("- `send_draft` (**writes**)") && !guide.contains("{TOOLS}"));
        let claude: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
            agent.join(".claude/settings.json"),
        )?)?;
        let listed = |key: &str, name: &str| {
            claude["permissions"][key]
                .as_array()
                .is_some_and(|names| names.iter().any(|item| item == name))
        };
        assert!(
            listed("allow", "mcp__moonmail__search") && listed("ask", "mcp__moonmail__send_draft")
        );
        assert!(!listed("allow", "mcp__moonmail__app_action"));
        for config in [
            ".mcp.json",
            "opencode.json",
            ".gemini/settings.json",
            ".codex/config.toml",
        ] {
            assert!(std::fs::read_to_string(agent.join(config))?.contains("moonmail"));
        }
        Ok(())
    }
}
