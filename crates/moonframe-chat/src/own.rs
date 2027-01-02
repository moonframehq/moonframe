//! With `[settings] builds = true`, an agent changes its own window without
//! asking. Such a chat works in its window's folder (`user:mods/<name>`, see
//! `place`), and each question about these is answered "allow once":
//! - edits of its Luau files and reads or edits of its own APP.md;
//! - a read of bundled Luau components from the app, packages or toolbox,
//!   or of a standalone Luau starter directly in the app's templates folder.
//! - the app's own tools for its agents (`look`, `act`, `run`): they reach only
//!   what its mods offer agents, and the app itself asks the user before a
//!   command that a mod says asks. Its accounts too (`accounts`,
//!   `account_request`): the app asks before a chat's first use of one, and
//!   before each change. Its boards: the app asks before a chat's first use
//!   of one another chat made, and the user sees each change;
//! - the command that checks the app, as the app gives it, or with its output
//!   cut by `tail` or `head`.
//!
//! In any chat of this computer's, so is a question about a plugin's tool, where
//! the user lets agents use that plugin's without asking ([`plugins`]).
//!
//! All else waits on the user, as does an edit that doesn't show each file
//! it touches. A window's Luau has no files or commands of its own, and
//! providers grant what they do by a mod's name, which its folder is. It can
//! show a web page (`ui.browser`), so what the agent knows can reach the web
//! through its window with no question asked.

use {
    crate::place,
    herdr_chat_protocol::{
        Command, EntryKind, Permission, PermissionId, PermissionKind, Tool, ToolContent, ToolKind,
        Transcript,
    },
    moonframe_providers::Editable,
    std::path::{Component, Path},
};

/// The answers to what `transcript` still asks in a mode the user picked for
/// not being asked: what waited when they picked it, which the agent goes on
/// waiting for, and anything it asks all the same. A plan waits for the user:
/// each way to approve one picks a mode that asks again.
pub(crate) fn freely(transcript: &Transcript) -> Vec<Command> {
    if !moonframe_chat_view::never_asks(transcript) {
        return Vec::new();
    }
    transcript
        .permissions
        .iter()
        .filter(|asked| asked.guest.is_none() && asked.question.is_none())
        .filter(|asked| {
            call(transcript, asked).is_none_or(|tool| tool.kind != ToolKind::SwitchMode)
        })
        .filter_map(once)
        .collect()
}

/// "Allow once" to `asked`, where it can be.
fn once(asked: &Permission) -> Option<Command> {
    let once = asked
        .options
        .iter()
        .find(|option| option.kind == PermissionKind::AllowOnce)?;
    Some(Command::Answer {
        option: once.id.clone(),
        permission: asked.id,
    })
}

/// The answers to what `transcript` asks that its agent, working in `cwd`,
/// needs no user for.
pub(crate) fn answers(
    transcript: &Transcript,
    cwd: &Path,
    editable: Option<&Editable>,
) -> Vec<Command> {
    if transcript.permissions.is_empty() {
        return Vec::new();
    }
    let Some(editable) = editable else {
        return Vec::new();
    };
    let Some(window) = place::window(cwd, editable) else {
        return Vec::new();
    };
    transcript
        .permissions
        .iter()
        .filter(|asked| {
            call(transcript, asked).is_some_and(|tool| {
                edits(tool, &window)
                    || reads(tool, editable, &window)
                    || manages(tool)
                    || checks(tool, &editable.check)
            })
        })
        .filter_map(once)
        .collect()
}

/// The answers to what `transcript` asks of plugins' tools that the user lets
/// agents use without asking, in any chat of this computer's. Only of servers
/// the app gave the chat, `given`: those win over an agent's own of the same
/// name, which a chat without them may have. A tool that asks each time still
/// does: the app asks then, not the agent.
pub(crate) fn plugins(transcript: &Transcript, given: &[String]) -> Vec<Command> {
    let trusted = |tool| {
        named(tool).is_some_and(|title| {
            let server = title
                .strip_prefix("mcp__")
                .and_then(|rest| rest.split_once("__"))
                .map(|(server, _)| server);
            server.is_some_and(|server| given.iter().any(|one| one == server))
                && moonframe_providers::mcp::is_trusted(title)
        })
    };
    transcript
        .permissions
        .iter()
        .filter(|asked| call(transcript, asked).is_some_and(trusted))
        .filter_map(once)
        .collect()
}

/// An edit an agent on another computer asks for, of files that by their paths
/// are its window's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Edit {
    pub(crate) permission: PermissionId,
    pub(crate) paths: Vec<String>,
    pub(crate) answer: Command,
}

/// What `transcript` asks that may be [`answers`]ed for an agent on another
/// computer, which works in its window's folder `cwd` there: edits of the
/// window alone. A path may lead elsewhere by a link, which only that computer
/// can tell (see `remote::edits`), so none is answered on this alone.
pub(crate) fn edits_there(transcript: &Transcript, cwd: &str) -> Vec<Edit> {
    let within = |path: &str| {
        let inner = path
            .strip_prefix(cwd)
            .and_then(|rest| rest.strip_prefix('/'));
        inner.is_some_and(|inner| {
            let name = inner.strip_prefix("components/").unwrap_or(inner);
            name.ends_with(".luau")
                && !name.contains(['/', '\\'])
                && !name.starts_with('.')
                && !name.contains(char::is_control)
        })
    };
    // Until its computer said where the chat works, no path is its window's.
    if !cwd.starts_with('/') {
        return Vec::new();
    }
    let asked = transcript.permissions.iter();
    asked
        .filter_map(|asked| {
            let tool = call(transcript, asked).filter(|tool| edits_only(tool, within))?;
            Some(Edit {
                permission: asked.id,
                paths: changed(tool).chain(&tool.locations).cloned().collect(),
                answer: once(asked)?,
            })
        })
        .collect()
}

/// The files whose changes `tool` shows.
fn changed(tool: &Tool) -> impl Iterator<Item = &String> {
    tool.content.iter().filter_map(|part| match part {
        ToolContent::Diff { path, .. } => Some(path),
        _ => None,
    })
}

/// The tool call `asked` is about; none for a guest's prompt or a question
/// with choices, which only the user answers.
fn call<'a>(transcript: &'a Transcript, asked: &Permission) -> Option<&'a Tool> {
    if asked.guest.is_some() || asked.question.is_some() {
        return None;
    }
    let id = asked.call_id.as_deref()?;
    transcript
        .entries
        .iter()
        .rev()
        .find_map(|entry| match &entry.kind {
            EntryKind::Tool(tool) if tool.call_id == id => Some(tool),
            _ => None,
        })
}

/// Only the exact local window file. This exception does not extend to
/// Markdown in components, templates, sibling windows or linked files.
fn spec(window: &Path, path: &Path) -> bool {
    if path
        .file_name()
        .is_none_or(|n| n != crate::versions::files::SPEC)
        || !window
            .ancestors()
            .nth(2)
            .is_some_and(|user| crate::words::is_window_cwd(window, user))
    {
        return false;
    }
    // The app may supply an ordinary drive path while the canonical
    // directory uses Windows' extended path prefix.
    let Some(parent) = path.parent() else {
        return false;
    };
    if !path.is_absolute()
        || parent.is_symlink()
        || parent.components().any(|c| c == Component::ParentDir)
        || parent.canonicalize().as_deref().ok() != Some(window)
    {
        return false;
    }
    match path.symlink_metadata() {
        Ok(meta) => crate::versions::files::regular_spec(&meta),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Whether `tool` only edits local window files, going by its changes
/// and the files it names, both.
fn edits(tool: &Tool, window: &Path) -> bool {
    edits_only(tool, |path| {
        spec(window, Path::new(path)) || holds(window, Path::new(path))
    })
}

/// Whether `tool` only edits files that are `own`.
fn edits_only(tool: &Tool, own: impl Fn(&str) -> bool) -> bool {
    // Something it does that is not shown as a file's change.
    let shown = |part: &ToolContent| matches!(part, ToolContent::Diff { .. });
    tool.kind == ToolKind::Edit
        && changed(tool).next().is_some()
        && tool.content.iter().all(shown)
        && changed(tool).chain(&tool.locations).all(|path| own(path))
}

/// Whether `tool` only reads its spec, bundled components or starters, going by the
/// files it names. They have to be there: a path that leads nowhere asks.
fn reads(tool: &Tool, editable: &Editable, window: &Path) -> bool {
    tool.kind == ToolKind::Read
        && tool.content.is_empty()
        && !tool.locations.is_empty()
        && tool.locations.iter().all(|place| {
            let path = Path::new(file(place));
            if !path.is_file() {
                return false;
            }
            spec(window, path)
                || editable
                    .layers
                    .iter()
                    .filter(|(role, _)| matches!(role.as_str(), "app" | "package" | "toolbox"))
                    .any(|(role, layer)| {
                        if layer
                            .join("components")
                            .canonicalize()
                            .is_ok_and(|dir| holds(&dir, path))
                        {
                            return true;
                        }
                        // Only direct, bundled starter files. Never follow a
                        // replaced templates directory out of the app.
                        let templates = layer.join("templates");
                        role == "app"
                            && path.parent() == Some(templates.as_path())
                            && !templates.is_symlink()
                            && templates.canonicalize().is_ok_and(|dir| holds(&dir, path))
                    })
        })
}

/// The file in `place`, which may end in the line a read starts at
/// (`/a/b.luau:20`).
fn file(place: &str) -> &str {
    match place.rsplit_once(':') {
        Some((path, line))
            if !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            path
        },
        _ => place,
    }
}

/// Whether `path` is a Luau file in `folder`, wherever links lead. Only a
/// whole path: an agent may read `~/a.luau` as another than this would.
fn holds(folder: &Path, path: &Path) -> bool {
    if !path.is_absolute()
        || path.components().any(|part| match part {
            Component::ParentDir => true,
            Component::Normal(name) => odd(name),
            _ => false,
        })
        || path.is_symlink()
    {
        return false;
    }
    // A file or folder being made goes by its nearest folder that exists.
    let Some(real) = path.ancestors().find_map(|there| {
        let rest = path.strip_prefix(there).ok()?;
        Some(there.canonicalize().ok()?.join(rest))
    }) else {
        return false;
    };
    real.starts_with(folder) && real.extension().is_some_and(|kind| kind == "luau")
}

/// Whether `name`, one part of a path, may lead elsewhere than it says: on
/// Windows a `:` names a stream inside another file, and a `/` in a path that
/// starts with `\\?\` is no separator here but may be one to the agent.
fn odd(name: &std::ffi::OsStr) -> bool {
    cfg!(windows) && name.to_string_lossy().contains([':', '/'])
}

/// What a server's tool is called, if `tool` is one: an agent names it by its
/// title, and gives a command, a file or a sub-agent another kind.
fn named(tool: &Tool) -> Option<&str> {
    let changes = |part: &ToolContent| matches!(part, ToolContent::Diff { .. });
    let plain = tool.kind == ToolKind::Other
        && tool.locations.is_empty()
        && !tool.content.iter().any(changes);
    plain.then_some(tool.title.as_str())
}

/// Whether `tool` is one the app gives its agents to manage it (`moonframe
/// mcp app`). `ssh_key` lets the chat it is asked from, and nothing else,
/// log in for a while where the user added the key, and what hosts it notes no
/// other chat hears of until they confirm them. `memory_add` and `memory_update` only
/// propose: the user is shown the words, and no other chat hears of them, nor
/// does anything change, until they keep them.
fn manages(tool: &Tool) -> bool {
    named(tool)
        .and_then(|title| title.strip_prefix("mcp__moonframe-"))
        .is_some_and(|name| {
            matches!(
                name,
                "accounts__account_request"
                    | "accounts__accounts"
                    | "app__act"
                    | "app__appear"
                    | "app__helpers"
                    | "app__look"
                    | "app__run"
                    | "boards__board_change"
                    | "boards__board_list"
                    | "boards__board_note"
                    | "boards__board_open"
                    | "boards__board_read"
                    | "boards__board_undo"
                    | "boards__progress_open"
                    | "boards__progress_report"
                    | "memories__memory_add"
                    | "memories__memory_search"
                    | "memories__memory_update"
                    | "ssh__ssh_key"
            )
        })
}

/// Whether `tool` runs `check` and nothing else but showing part of what it
/// says. A command is titled by its first line, with a note of any others,
/// which are then its content.
fn checks(tool: &Tool, check: &str) -> bool {
    let Some(after) = tool
        .title
        .strip_prefix('`')
        .and_then(|title| title.strip_suffix('`'))
        .and_then(|command| command.strip_prefix(check))
    else {
        return false;
    };
    tool.kind == ToolKind::Execute
        && !check.is_empty()
        && tool.content.is_empty()
        && shortens(after)
}

/// Whether `after`, what follows a command, is nothing or only cuts its
/// output as agents do: `2>&1`, and a pipe into `tail` or `head` with a
/// number of lines.
fn shortens(after: &str) -> bool {
    let mut words: Vec<&str> = after.split(' ').filter(|word| !word.is_empty()).collect();
    // `--check` going on as `--check-other` is another command.
    if !words.is_empty() && !after.starts_with(' ') {
        return false;
    }
    if words.first() == Some(&"2>&1") {
        words.remove(0);
    }
    let lines = |count: &str| !count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit());
    match words.as_slice() {
        [] | ["|", "tail" | "head"] => true,
        ["|", "tail" | "head", "-n", count] => lines(count),
        ["|", "tail" | "head", count] => count
            .strip_prefix("-n")
            .or_else(|| count.strip_prefix('-'))
            .is_some_and(lines),
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
