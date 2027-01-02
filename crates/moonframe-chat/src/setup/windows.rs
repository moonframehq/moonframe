//! The same pinned Windows npm packages for the Install and Copy buttons.
//! Never take a package name, flag or command line from a mod.
use {
    herdr_chat_protocol::Agent,
    moonkit_agents::{Catalog, Npm, Recipe},
    serde_json::Value,
};

fn arguments(agent: Agent) -> Option<Vec<String>> {
    let Recipe::Npm {
        npm: Npm::System,
        packages,
    } = Catalog::Sheprd.lookup(agent.name())?.windows_recipe()?
    else {
        return None;
    };
    Some(
        Npm::INSTALL_ARGS
            .iter()
            .map(|arg| (*arg).to_owned())
            .chain(packages.iter().map(|p| format!("{}@{}", p.name, p.version)))
            .collect(),
    )
}

pub(super) fn commands() -> Value {
    Value::Object(
        Agent::ALL
            .iter()
            .filter_map(|&agent| {
                let args = arguments(agent)?;
                let command = format!("npm.cmd {}", args.join(" "));
                Some((agent.name().to_owned(), Value::String(command)))
            })
            .collect(),
    )
}

fn npm(path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    // Node ships npm.cmd alongside npm.ps1. Avoid PowerShell execution policy
    // and never search relative to an agent's working directory.
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("npm.cmd"))
        .find(|file| file.is_file())
}

pub(crate) fn installable(_: super::Tools, path: &std::ffi::OsStr) -> Vec<&'static str> {
    if npm(path).is_none() {
        return Vec::new();
    }
    Agent::ALL
        .iter()
        .filter(|&&agent| arguments(agent).is_some())
        .map(|agent| agent.name())
        .collect()
}

pub(super) fn installer(
    agent: Agent,
    path: std::ffi::OsString,
) -> Result<impl FnOnce() -> Result<std::process::Command, String>, String> {
    let args = arguments(agent)
        .ok_or_else(|| format!("No Windows installer for {}", agent.display_name()))?;
    // Lookup on the install worker, after releasing the chat lock.
    Ok(move || {
        let program = npm(&path).ok_or("Install Node.js with npm and reopen Simple.")?;
        let mut command = std::process::Command::new(program);
        command.args(args).env("PATH", path).env("NO_COLOR", "1");
        Ok(command)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_offers_pinned_packages_including_the_acp_adapter() {
        let commands = commands();
        let codex = commands["codex"].as_str().unwrap_or_default();
        assert!(codex.starts_with("npm.cmd install --ignore-scripts -g @openai/codex@"));
        assert!(codex.contains(" @agentclientprotocol/codex-acp@"));
        assert!(commands.get("claude").is_none());
    }

    #[test]
    fn only_an_absolute_npm_shim_enables_install() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().as_os_str();
        let tools = super::super::Tools::default();
        assert!(installable(tools, path).is_empty());
        assert!(installer(Agent::Claude, path.to_owned()).is_err());
        let shim = dir.path().join("npm.cmd");
        std::fs::write(&shim, "")?;
        assert!(installable(tools, path).contains(&"codex"));
        let build = installer(Agent::Codex, path.to_owned()).map_err(std::io::Error::other)?;
        let cmd = build().map_err(std::io::Error::other)?;
        assert_eq!(cmd.get_program(), shim.as_os_str());
        assert!(cmd.get_args().any(|arg| arg == "--ignore-scripts"));
        // A stale Install button must not fall back to another executable.
        let build = installer(Agent::Codex, path.to_owned()).map_err(std::io::Error::other)?;
        std::fs::remove_file(shim)?;
        assert!(build().is_err());
        Ok(())
    }
}
