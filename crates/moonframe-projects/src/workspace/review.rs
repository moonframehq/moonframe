//! The repository, index and remote configuration the user reviewed.
//! Porcelain v2 gives both sides of a partially staged file, including the
//! staged blob id. Disable rename detection so each row owns one literal path.

use {
    super::{Answer, CHANGED, git, text},
    crate::{edit::version, open},
    serde_json::{Value, json},
    std::{fs, io::Read, path::Path, process::Stdio},
};

const MAX_FILES: usize = 300;
const MAX_PATCH: u64 = 256 * 1024;
const UNAVAILABLE: &str = "Could not read this Git repository. Check the path and file names.";

pub(super) struct Snapshot {
    revision: String,
    pub(super) branch: String,
    pub(super) unborn: bool,
    pub(super) sync: bool,
    upstream: String,
    ahead: usize,
    behind: usize,
    files: Vec<Value>,
    truncated: bool,
    conflict: bool,
}

impl Snapshot {
    pub(super) fn load(dir: &str) -> Result<Self, &'static str> {
        let root = Path::new(dir);
        if !root.join(".git").exists() {
            return Err(UNAVAILABLE);
        }
        let top = text(dir, &["rev-parse", "--show-toplevel"]).ok_or(UNAVAILABLE)?;
        let real = fs::canonicalize(root).map_err(|_| UNAVAILABLE)?;
        if fs::canonicalize(top.trim_end_matches(['\r', '\n']))
            .ok()
            .as_ref()
            != Some(&real)
        {
            return Err(UNAVAILABLE);
        }
        let raw = text(dir, &[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=dirty",
        ])
        .ok_or(UNAVAILABLE)?;
        let fetch = text(dir, &["remote", "get-url", "--all", "origin"]).unwrap_or_default();
        let push =
            text(dir, &["remote", "get-url", "--push", "--all", "origin"]).unwrap_or_default();
        // Compare exact URLs on confirmation without sending credentials to the view.
        let key = format!("{real:?}\0{raw}\0{fetch}\0{push}");
        let mut repo = Self {
            revision: version(key.as_bytes()),
            branch: String::new(),
            unborn: false,
            sync: false,
            upstream: String::new(),
            ahead: 0,
            behind: 0,
            files: Vec::new(),
            truncated: false,
            conflict: false,
        };
        for line in raw.split_terminator('\0') {
            if let Some(name) = line.strip_prefix("# branch.head ") {
                repo.branch = name.to_owned();
            } else if let Some(upstream) = line.strip_prefix("# branch.upstream ") {
                repo.upstream = upstream.to_owned();
            } else if let Some(counts) = line.strip_prefix("# branch.ab +") {
                if let Some((ahead, behind)) = counts.split_once(" -") {
                    repo.ahead = ahead.parse().unwrap_or(0);
                    repo.behind = behind.parse().unwrap_or(0);
                }
            } else if line == "# branch.oid (initial)" {
                repo.unborn = true;
            } else if !line.starts_with('#') {
                repo.file(line)?;
            }
        }
        if repo.branch.is_empty() {
            return Err(UNAVAILABLE);
        }
        repo.sync = !repo.unborn
            && repo.branch != "(detached)"
            && fetch.lines().count() == 1
            && push.lines().count() == 1;
        Ok(repo)
    }

    fn file(&mut self, line: &str) -> Result<(), &'static str> {
        if self.files.len() >= MAX_FILES {
            self.truncated = true;
            return Ok(());
        }
        let (index, work, path) = if let Some(path) = line.strip_prefix("? ") {
            (".", "?", path)
        } else if line.starts_with("u ") {
            self.conflict = true;
            (".", "U", line.splitn(11, ' ').nth(10).ok_or(UNAVAILABLE)?)
        } else {
            let fields = line.strip_prefix("1 ").ok_or(UNAVAILABLE)?;
            let path = fields.splitn(8, ' ').nth(7).ok_or(UNAVAILABLE)?;
            (&fields[..1], &fields[1..2], path)
        };
        if path.is_empty() || !open::inside(path) || path.chars().any(char::is_control) {
            return Err(UNAVAILABLE);
        }
        self.files
            .push(json!({ "path": path, "index": index, "work": work }));
        Ok(())
    }

    pub(super) fn check(&self, msg: &Value) -> Result<(), &'static str> {
        if msg["revision"] != self.revision {
            return Err(CHANGED);
        }
        Ok(())
    }

    pub(super) fn can_commit(&self) -> bool {
        !self.truncated && !self.conflict && self.files.iter().any(|file| file["index"] != ".")
    }

    pub(super) fn status(&self, dir: &str) -> Answer {
        let refs = text(dir, &[
            "for-each-ref",
            "--count=100",
            "--sort=-committerdate",
            "--format=%(refname:strip=2)",
            "refs/heads/",
        ])
        .ok_or(UNAVAILABLE)?;
        let branches: Vec<_> = refs.lines().collect();
        Ok(json!({
            "revision": self.revision, "branch": self.branch, "branches": branches,
            "sync": self.sync, "upstream": self.upstream, "ahead": self.ahead, "behind": self.behind,
            "files": self.files, "truncated": self.truncated, "can_commit": self.can_commit()
        }))
    }

    pub(super) fn diff(&self, dir: &str, msg: &Value) -> Answer {
        let path = msg["file"].as_str().ok_or(CHANGED)?;
        let file = self
            .files
            .iter()
            .find(|row| row["path"] == path)
            .ok_or(CHANGED)?;
        let staged = msg["staged"].as_bool().ok_or(CHANGED)?;
        let side = if staged {
            "index"
        } else {
            "work"
        };
        if file[side] == "." {
            return Err(CHANGED);
        }
        if staged {
            return patch(dir, &["diff", "--cached", "--", path], false);
        }
        // The index doesn't identify the worktree bytes. Include size
        // and mtime alongside the patch with its full Git object ids.
        let full = Path::new(dir).join(path);
        let mut stamp = None;
        if file["work"] != "D" {
            let meta = fs::symlink_metadata(&full).map_err(|_| CHANGED)?;
            if !meta.is_file() || !open::contained(dir, &full.to_string_lossy()) {
                return Err("Only regular files inside the repository can be staged here.");
            }
            stamp = Some((meta.len(), meta.modified().map_err(|_| CHANGED)?));
        }
        let mut diff = if file["work"] == "?" {
            patch(dir, &["diff", "--no-index", "--", "/dev/null", path], true)?
        } else {
            patch(dir, &["diff", "--", path], false)?
        };
        diff["version"] = json!(version(format!("{stamp:?}{}", diff["version"]).as_bytes()));
        Ok(diff)
    }
}

/// Only local branches, and only a commit from that branch's displayed log.
pub(super) fn history(dir: &str, msg: &Value) -> Answer {
    let branch = msg["branch"].as_str().unwrap_or_default();
    let name = if branch.is_empty() {
        "HEAD".to_owned()
    } else {
        let name = format!("refs/heads/{branch}");
        text(dir, &["check-ref-format", &name]).ok_or(CHANGED)?;
        name
    };
    let log = text(dir, &[
        "log",
        "-50",
        "--no-show-signature",
        "--format=%H%x09%as%x09%an%x09%s",
        &name,
        "--",
    ])
    .ok_or("No commits on this branch.")?;
    let rows: Vec<_> = log.lines().filter_map(|line| {
        let mut parts = line.splitn(4, '\t');
        let (sha, date, author, subject) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        Some(json!({ "sha": sha, "date": date, "author": author.chars().take(60).collect::<String>(),
            "subject": subject.chars().take(200).collect::<String>() }))
    }).collect();
    Ok(Value::Array(rows))
}

/// Read at most a preview, even for an enormous commit. No external tools
/// or text conversion filters, and no output from stderr in the reply.
pub(super) fn patch(dir: &str, args: &[&str], untracked: bool) -> Answer {
    const FAILED: &str = "Could not read this diff. Refresh and try again.";
    let mut child = git(dir)
        .arg(args[0])
        .args([
            "--full-index",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
        ])
        .args(&args[1..])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| FAILED)?;
    let mut bytes = Vec::new();
    let output = child.stdout.take().ok_or(FAILED)?;
    let read = output.take(MAX_PATCH + 1).read_to_end(&mut bytes);
    let large = bytes.len() as u64 > MAX_PATCH;
    if large || read.is_err() {
        let _ = child.kill();
    }
    let done = child.wait().map_err(|_| FAILED)?;
    if read.is_err() || !(large || done.success() || (untracked && done.code() == Some(1))) {
        return Err(FAILED);
    }
    let raw = String::from_utf8_lossy(&bytes);
    let mut truncated = large;
    let lines: Vec<_> = raw
        .lines()
        .take(1500)
        .map(|line| {
            truncated |= line.len() > 1000;
            line.chars().take(1000).collect::<String>()
        })
        .collect();
    truncated |= raw.lines().nth(1500).is_some();
    Ok(json!({ "lines": lines, "truncated": truncated, "version": version(&bytes) }))
}
