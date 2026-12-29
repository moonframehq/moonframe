//! The files a commit awaiting review changes, so the dialog names them
//! beside hashes nobody can read. Git answers in the chat's folder, on a
//! thread of its own: the provider never waits for it but when the user asks
//! to review, and then briefly.
//!
//! The folder is the agent's, and so is its repository's configuration:
//! nothing here may run what that names. Only trees are compared, with no
//! index, hook, pager, replacement, external diff or fetch of a missing
//! object. An agent that forges the repository's own object files can still
//! change what is listed: the hashes shown beside it are what is signed.

use {
    super::consent::rows,
    std::{
        cell::OnceCell,
        io::Read as _,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        sync::mpsc,
        time::Duration,
    },
};

/// How long Git may take, and the review waits for it.
const ANSWERS: Duration = Duration::from_secs(3);
/// Most of Git's answer that is read.
const MAX_READ: u64 = 256 * 1024;
/// Most files named.
const MAX_FILES: usize = 500;

pub(super) struct Changes {
    reading: mpsc::Receiver<Vec<String>>,
    read: OnceCell<Vec<String>>,
}

impl Changes {
    /// Starts reading what `tree` changes from the first of `parents`.
    pub(super) fn read(folder: Option<PathBuf>, tree: String, parents: Vec<String>) -> Self {
        let (tell, reading) = mpsc::channel();
        let list = move || {
            let _ = tell.send(list(folder.as_deref(), &tree, &parents));
        };
        // Not started: the review says it does not know.
        let _ = std::thread::Builder::new()
            .name("env-commit-files".to_owned())
            .spawn(list);
        Self {
            reading,
            read: OnceCell::new(),
        }
    }

    /// The rows the review shows, waiting for Git at most [`ANSWERS`].
    pub(super) fn rows(&self) -> Vec<String> {
        if let Some(read) = self.read.get() {
            return read.clone();
        }
        let Ok(read) = self.reading.recv_timeout(ANSWERS) else {
            return unknown("Git did not answer in time");
        };
        self.read.get_or_init(|| read).clone()
    }
}

fn unknown(why: &str) -> Vec<String> {
    rows(format!("Changed files  unknown: {why}").as_bytes())
}

fn object(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn list(folder: Option<&Path>, tree: &str, parents: &[String]) -> Vec<String> {
    let Some(folder) = folder else {
        return unknown("this chat has no folder");
    };
    if !object(tree) || !parents.iter().all(|parent| object(parent)) {
        return unknown("the commit names no tree");
    }
    let answer = match parents.first() {
        Some(parent) => git(folder, &[
            "diff-tree",
            "-r",
            "-z",
            "--name-status",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            parent,
            tree,
        ]),
        None => git(folder, &["ls-tree", "-r", "-z", "--name-only", tree]),
    };
    let Some((answer, whole)) = answer else {
        return unknown("this tree or its parent is not in the chat folder's repository");
    };
    let mut fields: Vec<&[u8]> = answer.split(|byte| *byte == 0).collect();
    // What follows the last NUL: nothing, or a name cut short.
    fields.pop();
    let files: Vec<Vec<u8>> = if parents.is_empty() {
        fields.iter().map(|name| named(b"A", name)).collect()
    } else {
        let (pairs, _) = fields.as_chunks::<2>();
        pairs
            .iter()
            .map(|[status, name]| named(status, name))
            .collect()
    };
    let from = match parents.len() {
        0 => "a first commit",
        1 => "from its parent",
        _ => "a merge, from its first parent",
    };
    let cut = !whole || files.len() > MAX_FILES;
    let count = if cut {
        format!("the first {}", files.len().min(MAX_FILES))
    } else {
        files.len().to_string()
    };
    let title = format!("Changed files  {count}, {from}, read in the chat's folder");
    let mut shown = rows(title.as_bytes());
    for file in files.iter().take(MAX_FILES) {
        shown.extend(rows(file));
    }
    if cut {
        shown.push("More files change than are listed here.".to_owned());
    }
    shown
}

fn named(status: &[u8], name: &[u8]) -> Vec<u8> {
    [b"  ", status, b"  ", name].concat()
}

/// What Git prints for `args` in `folder`, and whether that is all of it;
/// none when it fails or takes too long.
fn git(folder: &Path, args: &[&str]) -> Option<(Vec<u8>, bool)> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(folder)
        .args(["--no-pager", "--no-replace-objects"])
        .args(["-c", "protocol.allow=never", "-c", "core.fsmonitor=false"])
        .args(args)
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // The app's own environment must not point Git elsewhere.
    for name in [
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_WORK_TREE",
    ] {
        command.env_remove(name);
    }
    let mut child = command.spawn().ok()?;
    let mut printed = child.stdout.take()?;
    let (tell, told) = mpsc::channel();
    let reads = std::thread::Builder::new()
        .name("env-commit-files-read".to_owned())
        .spawn(move || {
            let mut bytes = Vec::new();
            let _ = (&mut printed).take(MAX_READ + 1).read_to_end(&mut bytes);
            let _ = tell.send(bytes);
        });
    let bytes = reads.ok().and_then(|_| told.recv_timeout(ANSWERS).ok());
    let whole = bytes
        .as_ref()
        .is_some_and(|bytes| bytes.len() as u64 <= MAX_READ);
    // Silent, or still printing what is not read: it is not waited for.
    if !whole {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    let mut bytes = bytes?;
    if whole {
        return status.success().then_some((bytes, true));
    }
    bytes.truncate(MAX_READ as usize);
    Some((bytes, false))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn run(folder: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", folder)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn the_review_names_the_files_a_tree_changes() {
        let folder =
            std::env::temp_dir().join(format!("moonframe-env-changes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        run(&folder, &["init", "-q"]);
        std::fs::write(folder.join("kept.txt"), "one").unwrap();
        std::fs::write(folder.join("caf\u{e9}.txt"), "one").unwrap();
        run(&folder, &["add", "."]);
        let first = run(&folder, &["write-tree"]);
        std::fs::write(folder.join("kept.txt"), "two").unwrap();
        std::fs::write(folder.join("new.txt"), "new").unwrap();
        run(&folder, &["add", "."]);
        let second = run(&folder, &["write-tree"]);

        let root = Changes::read(Some(folder.clone()), first.clone(), Vec::new()).rows();
        assert!(root[0].contains("2, a first commit"), "{root:?}");
        assert!(root.contains(&"  A  kept.txt".to_owned()));
        // Escaped as the commit is: no name can pass for another.
        assert!(root.contains(&r"  A  caf\xc3\xa9.txt".to_owned()));

        let later = list(Some(&folder), &second, std::slice::from_ref(&first));
        assert!(later[0].contains("2, from its parent"), "{later:?}");
        assert!(later.contains(&"  M  kept.txt".to_owned()));
        assert!(later.contains(&"  A  new.txt".to_owned()));

        let absent = "0123456789012345678901234567890123456789".to_owned();
        for rows in [
            list(Some(&folder), &absent, &[]),
            list(Some(&folder), &second, &[absent]),
            list(Some(&folder), "--output=/tmp/x", &[]),
            list(None, &second, &[]),
        ] {
            assert!(rows.concat().contains("unknown"), "{rows:?}");
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}
