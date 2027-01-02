//! Goose is an ACP command, outside Sheprd's built-in agent registry.
//! Only expose the fixed command on Simple's local computer.

use {
    super::{Bounds, HELP_MAX_BYTES, HELP_TIMEOUT, Offer, Spawn, bounded},
    std::{ffi::OsStr, path::PathBuf, process::Command, time::Instant},
};

pub(crate) const ID: &str = "goose";
pub(crate) const MISSING: &str = "Goose is unavailable. Install the Goose CLI with ACP support, run `goose configure`, then open a new chat or choose another agent.";

/// Other programs also install a binary called goose. Check for the ACP
/// subcommand, without opening a session or contacting a model. Both this
/// check and the launch run on provider workers.
fn executable(path: &OsStr, bounds: &Bounds<'_>) -> Option<PathBuf> {
    let program = moonframe_providers::program::find(ID, path).filter(|p| p.is_absolute())?;
    let output = bounded::output(
        super::helper(&program)
            .args(["acp", "--help"])
            .env("PATH", path),
        &Bounds {
            deadline: bounds.deadline.min(Instant::now() + HELP_TIMEOUT),
            keep: HELP_MAX_BYTES,
            cancelled: bounds.cancelled,
        },
    )
    .ok()?;
    let help = String::from_utf8_lossy(&output);
    (help.contains("goose acp") || help.contains("goose.exe acp")).then_some(program)
}

pub(super) fn inventory(offers: &mut Vec<Offer>, path: &OsStr, bounds: &Bounds<'_>) {
    offers.retain(|offer| offer.agent != ID);
    if executable(path, bounds).is_some() {
        offers.push(Offer::named(ID));
    }
}

pub(super) fn command(
    command: &mut Command,
    spawn: &Spawn<'_>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let bounds = Bounds {
        deadline: Instant::now() + HELP_TIMEOUT,
        keep: HELP_MAX_BYTES,
        cancelled,
    };
    // Check again on resume or if the CLI went away since discovery.
    let program = executable(spawn.path, &bounds).ok_or(MISSING)?;
    if let Some(session) = spawn.load {
        // A custom command has no Sheprd thread. Require session/load to
        // succeed instead of sending new prompts to an empty session.
        command.arg("--resume").arg(session);
    } else if spawn.asks {
        // Goose otherwise defaults to automatic approval.
        command.env("GOOSE_MODE", "approve");
    }
    command
        .args(["--name", "Goose", "--"])
        .arg(program)
        .arg("acp");
    Ok(())
}

// keep-sorted start
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod live;
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests;
// keep-sorted end
