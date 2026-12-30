//! Simple's guarded Git pane. Reads run on the provider thread. Writes
//! share the existing single job slot, but never use the global selection,
//! `commit -a` semantics, or the public last-action channel.

mod review;

use {
    super::{Data, Done, Handle, Origin, Projects, git::command},
    review::{Snapshot, history, patch},
    serde_json::{Value, json},
    std::{
        path::Path,
        process::{Command, Stdio},
    },
};

type Answer = Result<Value, &'static str>;

const CHANGED: &str = "The repository changed. Refresh and review it again.";

fn instance(from: &str) -> bool {
    // Only the top-level mod instance. No owner prefixes, component
    // descendants or additional instance separators.
    from.strip_prefix("git-workspace#git-")
        .is_some_and(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(super) struct Reply {
    origin: Origin,
    to: String,
    body: Value,
}

impl Reply {
    fn new(origin: Origin, to: String, msg: &Value, result: Answer) -> Self {
        let mut body = json!({
            "git_reply": msg["git"], "project": msg["project"], "request": msg["request"]
        });
        match result {
            Ok(data) => body["data"] = data,
            Err(error) => body["error"] = json!(error),
        }
        Self { origin, to, body }
    }

    pub(super) fn send(self, host: &Handle) {
        match moonframe_providers::from_json(&self.body) {
            Ok(msg) => host.send_to_origin(self.origin, &self.to, msg),
            Err(problem) => host.fail(problem.to_string()),
        }
    }
}

impl Projects {
    pub(super) fn workspace(&mut self, host: &Handle, from: &str, msg: Value) {
        if !instance(from) || host.settings().get("git_workspace") != Some(&Data::Bool(true)) {
            return;
        }
        let answer = |result| Reply::new(host.origin(), from.to_owned(), &msg, result).send(host);
        let Some(dir) = msg["project"].as_str() else {
            return;
        };
        if !Path::new(dir).is_absolute() || dir.chars().any(char::is_control) || !self.knows(dir) {
            return answer(Err("Open a repository in a project folder, then refresh."));
        }
        let op = msg["git"].as_str().unwrap_or_default();
        if !matches!(op, "stage" | "unstage" | "commit" | "pull" | "push") {
            return answer(read(dir, op, &msg));
        }
        if self.running.is_some() {
            return answer(Err("Another Git operation is running. Try again shortly."));
        }
        self.running = Some(op.to_owned());
        let origin = host.origin();
        let to = from.to_owned();
        self.start(move || {
            let dir = msg["project"].as_str().unwrap_or_default();
            let result = write(dir, &msg);
            Done::Workspace(Reply::new(origin, to, &msg, result))
        });
    }
}

fn git(dir: &str) -> Command {
    let mut git = command("git");
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
    ] {
        git.env_remove(name);
    }
    git.current_dir(dir)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["--literal-pathspecs", "-c", "core.fsmonitor=false"])
        .stderr(Stdio::null());
    git
}

fn text(dir: &str, args: &[&str]) -> Option<String> {
    let output = git(dir).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn read(dir: &str, op: &str, msg: &Value) -> Answer {
    let repo = Snapshot::load(dir)?;
    if op == "status" {
        return repo.status(dir);
    }
    repo.check(msg)?;
    match op {
        "diff" => repo.diff(dir, msg),
        "history" => history(dir, msg),
        "show" => {
            let commits = history(dir, msg)?;
            let sha = msg["sha"].as_str().ok_or(CHANGED)?;
            let found = commits
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["sha"] == sha));
            if !found {
                return Err(CHANGED);
            }
            patch(
                dir,
                &[
                    "show",
                    "--format=",
                    "--no-show-signature",
                    "--first-parent",
                    sha,
                    "--",
                ],
                false,
            )
        },
        _ => Err("Unknown Git request"),
    }
}

fn write(dir: &str, msg: &Value) -> Answer {
    let repo = Snapshot::load(dir)?;
    repo.check(msg)?;
    let op = msg["git"].as_str().ok_or(CHANGED)?;
    let mut cmd = git(dir);
    let error = match op {
        "stage" | "unstage" => {
            let staged = op == "unstage";
            if msg["staged"] != staged || repo.diff(dir, msg)?["version"] != msg["version"] {
                return Err(CHANGED);
            }
            let path = msg["file"].as_str().ok_or(CHANGED)?;
            if !staged {
                cmd.args(["add", "--", path]);
            } else if repo.unborn {
                cmd.args(["rm", "--cached", "--", path]);
            } else {
                cmd.args(["reset", "-q", "HEAD", "--", path]);
            }
            "Could not update the index. Check the file and refresh."
        },
        "commit" => {
            let message = msg["message"].as_str().ok_or("Enter a commit message.")?;
            if message.trim().is_empty() || message.len() > 4096 || message.contains('\0') {
                return Err("Enter a commit message of up to 4096 bytes.");
            }
            if !repo.can_commit() {
                return Err("Review the staged changes before committing.");
            }
            cmd.args(["commit", "-m", message]);
            "Commit failed. Check your Git identity, signing and hooks."
        },
        "pull" | "push" => {
            if !repo.sync {
                return Err("Sync needs a branch and a single origin remote.");
            }
            let target = format!("refs/heads/{}", repo.branch);
            if op == "pull" {
                cmd.args([
                    "pull",
                    "--ff-only",
                    "--no-rebase",
                    "--no-recurse-submodules",
                    "origin",
                    &target,
                ]);
                "Could not fast-forward. Check origin, access and local changes."
            } else {
                cmd.args([
                    "push",
                    "--no-follow-tags",
                    "--recurse-submodules=no",
                    "origin",
                    &format!("HEAD:{target}"),
                ]);
                "Push failed. Check origin, access and incoming commits."
            }
        },
        _ => return Err("Unknown Git operation"),
    };
    // A remote or hook can print credentials. Never forward its output.
    if !cmd
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
    {
        return Err(error);
    }
    Ok(json!({ "ok": true }))
}
