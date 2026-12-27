//! Recording builds can attach the normal provider to Sheprd's scripted ACP peer.
//! Sheprd owns the fixture format, pacing, and the turn's cancellation semantics.
use {
    serde_json::Value,
    std::path::{Path, PathBuf},
};

pub(super) const AGENT: &str = "Mockup";

/// Whether the history leaves `agent`'s chats out. Scripted ones are not the
/// user's, but in a build made to record, what is filmed has to list them.
pub(super) fn left_out(agent: &str) -> bool {
    agent == AGENT && !cfg!(feature = "chat-recording")
}

/// Names the environment variable with the MCP servers of a scripted agent, as
/// a JSON list: `sheprd-acp mockup` takes none itself.
pub(super) const SERVERS_ENV: &str = "MOONFRAME_RECORDING_MCP";

/// Whether a scripted agent gets the app's tools, as the others do. Only in a
/// build made to record, whose script may then show them at work.
pub(super) fn has_tools() -> bool {
    cfg!(feature = "chat-recording")
}

/// A validated absolute fixture path, only when explicitly configured.
pub(super) fn configure(
    settings: &Value,
    dir: &Path,
    program: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    settings
        .get("fixture")
        .map(|file| fixture(file, dir, program))
        .transpose()
}

#[cfg(not(feature = "chat-recording"))]
fn fixture(_: &Value, _: &Path, _: Option<&Path>) -> Result<PathBuf, String> {
    Err("a chat fixture requires a Moonframe chat-recording build".into())
}

#[cfg(feature = "chat-recording")]
fn fixture(fixture: &Value, dir: &Path, program: Option<&Path>) -> Result<PathBuf, String> {
    let path = dir.join(
        fixture
            .as_str()
            .filter(|p| !p.is_empty())
            .ok_or("fixture must name a JSON file")?,
    );
    let path = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let program = program.ok_or("a chat fixture needs sheprd-acp built with integration-test")?;
    // EOF makes the peer validate the file and exit without starting a session.
    let result = std::process::Command::new(program)
        .arg("mockup-serve")
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    if !result.status.success() {
        return Err(format!(
            "cannot load {} with {} (needs integration-test): {}",
            path.display(),
            program.display(),
            String::from_utf8_lossy(&result.stderr).trim()
        ));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use {super::*, serde_json::json};

    #[test]
    fn ordinary_settings_use_the_normal_agent_even_in_recording_builds() {
        assert!(matches!(
            configure(&json!({"agent": "claude"}), Path::new("."), None),
            Ok(None)
        ));
    }

    #[cfg(not(feature = "chat-recording"))]
    #[test]
    fn production_refuses_a_fixture_before_opening_it_or_launching_a_program() {
        let result = configure(&json!({"fixture": "absent.json"}), Path::new("."), None);
        assert!(matches!(result, Err(message) if message.contains("chat-recording")));
    }

    #[cfg(feature = "chat-recording")]
    #[test]
    fn missing_or_non_path_fixtures_fail_without_starting_a_live_agent() {
        for fixture in [json!(3), json!(""), json!("absent.json")] {
            assert!(configure(&json!({"fixture": fixture}), Path::new("."), None).is_err());
        }
    }
}
