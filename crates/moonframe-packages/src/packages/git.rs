//! Running git on a package's clone.

use {
    super::printable,
    std::{
        ffi::OsStr,
        io::{self, Read as _, Seek as _, Write as _},
        path::Path,
        process::{Command, Output, Stdio},
    },
};

/// Runs git in `dir`, never asking for a password: a private repository
/// needs credentials git already has.
pub(super) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_with(dir, &[], args)
}

/// [`git`], with `set` in its environment.
pub(super) fn git_with(
    dir: &Path,
    set: &[(&str, &OsStr)],
    args: &[&str],
) -> Result<String, String> {
    let output = command(dir, args)
        .envs(set.iter().copied())
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    answer(args, &output)
}

/// [`git`], given `input` to read.
pub(super) fn git_fed(dir: &Path, args: &[&str], input: &str) -> Result<String, String> {
    let failed = |error: io::Error| format!("cannot run git: {error}");
    // From a file, as a pipe could fill while git waits to answer.
    let mut file = tempfile::tempfile().map_err(failed)?;
    file.write_all(input.as_bytes()).map_err(failed)?;
    file.rewind().map_err(failed)?;
    let output = command(dir, args).stdin(file).output().map_err(failed)?;
    answer(args, &output)
}

/// [`git`], for what a repository decides the size of: over `most` bytes of
/// it are an error, with no more than those ever held.
pub(super) fn git_within(dir: &Path, args: &[&str], most: u64) -> Result<String, String> {
    let failed = |error: io::Error| format!("cannot run git: {error}");
    // A file, as a pipe nobody reads could fill and stop git.
    let mut said = tempfile::tempfile().map_err(failed)?;
    let mut child = command(dir, args)
        .stdout(Stdio::piped())
        .stderr(said.try_clone().map_err(failed)?)
        .spawn()
        .map_err(failed)?;
    let mut stdout = Vec::new();
    let read = match child.stdout.take() {
        Some(pipe) => pipe.take(most + 1).read_to_end(&mut stdout),
        None => Ok(0),
    };
    let over = stdout.len() as u64 > most;
    if over || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(failed)?;
    read.map_err(failed)?;
    if over {
        return Err(format!(
            "git {}: the repository answers with over {} MB",
            args[0],
            most / 1024 / 1024
        ));
    }
    let mut stderr = Vec::new();
    said.rewind().map_err(failed)?;
    said.read_to_end(&mut stderr).map_err(failed)?;
    answer(args, &Output {
        status,
        stdout,
        stderr,
    })
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        // A program that reading the files would run: whoever can write in
        // an installed package could name one in its `.git/config`.
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

fn answer(args: &[&str], output: &Output) -> Result<String, String> {
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    // How a missing or private repository answers over HTTPS.
    let hint = if stderr.contains("terminal prompts disabled") {
        "\n(no such public repository: check the name, or use an SSH URL for a private one)"
    } else {
        ""
    };
    Err(format!("git {}: {}{hint}", args[0], stderr.trim()))
}

/// Checks out what `reference` names, preferring the remote's branch of
/// that name, else the remote's default branch.
pub(super) fn checkout(dir: &Path, reference: Option<&str>) -> Result<(), String> {
    let target = resolve(dir, reference)?;
    git(dir, &["checkout", "--quiet", "--detach", &target])
        .map_err(|problem| format!("cannot check out {}: {problem}", short(&target)))?;
    // What was reviewed is what runs, whatever names the repository holds.
    if let Some(commit) = reference.filter(|reference| is_commit(reference))
        && !head(dir)?.eq_ignore_ascii_case(commit)
    {
        return Err(format!("{} is not the commit checked out", short(commit)));
    }
    Ok(())
}

/// Whether `reference` is a commit's full hash. It then names that commit
/// alone, never a branch or tag its repository gave the same name.
fn is_commit(reference: &str) -> bool {
    matches!(reference.len(), 40 | 64) && reference.bytes().all(|c| c.is_ascii_hexdigit())
}

/// The commit `reference` names, as [`checkout`] picks it.
pub(super) fn resolve(dir: &Path, reference: Option<&str>) -> Result<String, String> {
    // From a hand-edited packages.toml, git would read it as an option.
    if let Some(reference) = reference.filter(|reference| reference.starts_with('-')) {
        return Err(format!("`{}` is not a ref", printable(reference)));
    }
    let target = match reference {
        None => "refs/remotes/origin/HEAD".to_owned(),
        Some(reference) if is_commit(reference) => reference.to_owned(),
        Some(reference) => {
            // In full, so a tag called `origin/...` cannot stand for it.
            let branch = format!("refs/remotes/origin/{reference}");
            if git(dir, &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{branch}^{{commit}}"),
            ])
            .is_ok()
            {
                branch
            } else {
                reference.to_owned()
            }
        },
    };
    git(dir, &[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{target}^{{commit}}"),
    ])
    .map_err(|_| format!("no branch, tag, or commit {target}"))
}

pub(super) fn head(dir: &Path) -> Result<String, String> {
    git(dir, &["rev-parse", "HEAD"])
}

pub(super) fn short(commit: &str) -> String {
    commit.chars().take(7).collect()
}
